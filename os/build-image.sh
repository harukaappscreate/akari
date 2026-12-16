#!/bin/bash
# Assembles the bootable USB image from the root filesystem built by os/Dockerfile.
# Runs on an x86-64 Linux machine with Docker and sudo (GitHub Actions' ubuntu-24.04).
#
#   out/akari.img        GPT disk: EFI (512 MiB, FAT32) + AKARI-ROOT (ext4)
#   out/akari.img.xz     what you write to the USB stick (balenaEtcher reads .xz)
#   out/akari-update.tar.gz   the same version as an in-place update for a running
#                        Akari (os/rootfs/usr/lib/akari/akari-update)
#
# The data partition is NOT in the image: it is created from the rest of the stick
# on first boot (os/rootfs/usr/lib/akari/akari-data).
set -euo pipefail

cd "$(dirname "$0")/.."
OUT=${OUT:-out}
ROOT_SIZE_MIB=${ROOT_SIZE_MIB:-12288}
EFI_SIZE_MIB=512
WORK=$OUT/image
mkdir -p "$OUT"
sudo rm -rf "$WORK"
mkdir -p "$WORK"

echo "== building the root filesystem (docker)"
docker build -f os/Dockerfile -t akari-rootfs:latest .

echo "== exporting"
cid=$(docker create akari-rootfs:latest /bin/true)
sudo mkdir -p "$WORK/rootfs"
docker export "$cid" | sudo tar -x --numeric-owner -C "$WORK/rootfs"
docker rm "$cid" > /dev/null
R=$WORK/rootfs

# files Docker manages inside containers
sudo rm -f "$R/.dockerenv"
sudo cp os/rootfs/etc/hostname "$R/etc/hostname"
sudo cp os/rootfs/etc/hosts "$R/etc/hosts"
sudo rm -f "$R/etc/resolv.conf"
sudo ln -s ../run/systemd/resolve/stub-resolv.conf "$R/etc/resolv.conf"
sudo truncate -s 0 "$R/etc/machine-id"

# kernel and initramfs under stable names for grub.cfg
kver=$(ls "$R/lib/modules" | sort -V | tail -1)
echo "kernel: $kver"
[ -e "$R/boot/vmlinuz" ] || sudo ln -s "vmlinuz-$kver" "$R/boot/vmlinuz"
[ -e "$R/boot/initrd.img" ] || sudo ln -s "initrd.img-$kver" "$R/boot/initrd.img"
ls -la "$R/boot"
test -s "$R/boot/initrd.img-$kver" || { echo "initramfs missing"; exit 1; }

# every shared library Akari needs must be inside the image (CUDA comes on first boot)
missing=$(for b in usr/lib/akari/akari-core usr/lib/akari/libakari_native_cpu.so usr/lib/akari/libakari_native_cuda.so; do
    sudo chroot "$R" ldd "/$b" | { grep 'not found' || true; } \
        | { grep -vE 'libcuda\.so|libcudart\.so|libcublas(Lt)?\.so' || true; } | sed "s|^|$b: |"
done)
if [ -n "$missing" ]; then
    echo "missing libraries in the image:"
    echo "$missing"
    exit 1
fi
echo "library check: ok"

# list of the Ubuntu packages inside (published with the image; see THIRD_PARTY_NOTICES.md)
dpkg-query --admindir="$R/var/lib/dpkg" -W -f='${Package}\t${Version}\t${source:Package}\n' | sort > "$OUT/packages.txt"
sudo mkdir -p "$R/usr/share/doc/akari"
sudo cp "$OUT/packages.txt" "$R/usr/share/doc/akari/packages.txt"
echo "$(wc -l < "$OUT/packages.txt") packages"

# build number (the release is image-<build>) and where updates come from
BUILD=${GITHUB_RUN_NUMBER:-0}
REPO=${GITHUB_REPOSITORY:-harukaappscreate/akari}
git_rev=$(git rev-parse --short HEAD 2>/dev/null || echo dev)
today=$(date +%Y-%m-%d)
jq -n --argjson build "$BUILD" --arg commit "$git_rev" --arg date "$today" --arg repo "$REPO" \
    '{build: $build, commit: $commit, date: $date, repo: $repo}' | sudo tee "$R/usr/share/akari/build.json"
echo "#$BUILD $today $git_rev" | sudo tee "$R/usr/share/akari/ui/version.txt" > /dev/null
sudo mkdir -p "$R/etc/akari"
echo "REPO=$REPO" | sudo tee "$R/etc/akari/update.conf" > /dev/null

echo "== update bundle"
# Akari's own directories whole, plus every file Akari puts into Ubuntu (os/rootfs),
# all under root/ and taken from the finished root filesystem (owners and modes as installed)
U=$WORK/update
mkdir -p "$U"
(cd os/rootfs && find . -mindepth 1 -printf '%P\n' | grep -vE '^usr/lib/akari(/|$)|^usr/share/akari(/|$)' | sort) > "$U/overlay.list"
echo etc/akari >> "$U/overlay.list"
echo etc/akari/update.conf >> "$U/overlay.list"
words() { grep -vE '^[[:space:]]*#' "$1" | grep -o '[^[:space:]]\+' | jq -R . | jq -sc .; }
units=$(find "$R/etc/systemd/system" -path '*.wants/akari-*' -printf '%f\n' | sort -u | jq -R . | jq -sc .)
jq -n --argjson build "$BUILD" --arg commit "$git_rev" --arg date "$today" \
      --argjson packages "$(words os/packages.txt)" \
      --argjson cuda "$(words out/native/cuda-runtime-packages)" \
      --argjson units "$units" \
    '{format: 1, build: $build, commit: $commit, date: $date,
      packages: $packages, cuda_packages: $cuda, units: $units}' | tee "$U/manifest.json"
sudo tar -C "$R" --numeric-owner --transform 's,^,root/,S' -cf "$U/update.tar" \
    usr/lib/akari usr/share/akari usr/share/doc/akari
sudo tar -C "$R" --numeric-owner --transform 's,^,root/,S' --no-recursion -rf "$U/update.tar" -T "$U/overlay.list"
sudo tar -C "$U" --owner=0 --group=0 -rf "$U/update.tar" manifest.json
sudo chown "$(id -u):$(id -g)" "$U/update.tar"
gzip -6 -c "$U/update.tar" > "$OUT/akari-update.tar.gz"
(cd "$OUT" && sha256sum akari-update.tar.gz | tee akari-update.tar.gz.sha256)
tar -tzf "$OUT/akari-update.tar.gz" | sed -n '1,5p;/manifest/p'

echo "== EFI partition"
EFI=$WORK/efi
mkdir -p "$EFI/EFI/BOOT" "$EFI/EFI/ubuntu"
cp "$R/usr/lib/akari/efi/shimx64.efi" "$EFI/EFI/BOOT/BOOTX64.EFI"
cp "$R/usr/lib/akari/efi/grubx64.efi" "$EFI/EFI/BOOT/grubx64.efi"
[ -f "$R/usr/lib/akari/efi/mmx64.efi" ] && cp "$R/usr/lib/akari/efi/mmx64.efi" "$EFI/EFI/BOOT/mmx64.efi"
# the signed GRUB looks for its config next to itself or in /EFI/ubuntu
for d in "$EFI/EFI/BOOT" "$EFI/EFI/ubuntu"; do
    cat > "$d/grub.cfg" <<'EOF'
search --no-floppy --label AKARI-ROOT --set=root
set prefix=($root)/boot/grub
configfile ($root)/boot/grub/grub.cfg
EOF
done
truncate -s "${EFI_SIZE_MIB}M" "$WORK/efi.vfat"
mkfs.vfat -F 32 -n AKARI-EFI "$WORK/efi.vfat" > /dev/null
mcopy -s -i "$WORK/efi.vfat" "$EFI/EFI" ::/
mdir -/ -i "$WORK/efi.vfat" ::/EFI

echo "== root partition (ext4, ${ROOT_SIZE_MIB} MiB)"
used_kb=$(sudo du -sk "$R" | cut -f1)
echo "root filesystem uses $((used_kb / 1024)) MiB"
if [ $((used_kb / 1024 + 2500)) -gt "$ROOT_SIZE_MIB" ]; then
    echo "root partition too small for the files plus the NVIDIA driver"
    exit 1
fi
truncate -s "${ROOT_SIZE_MIB}M" "$WORK/root.ext4"
# features GRUB can read; no orphan_file / metadata_csum_seed
sudo mkfs.ext4 -q -F -L AKARI-ROOT -O ^orphan_file,^metadata_csum_seed -E root_owner=0:0 -d "$R" "$WORK/root.ext4"
sudo chown "$(id -u):$(id -g)" "$WORK/root.ext4"
e2fsck -fn "$WORK/root.ext4"

echo "== disk image"
IMG=$OUT/akari.img
total_mib=$((1 + EFI_SIZE_MIB + ROOT_SIZE_MIB + 1))
rm -f "$IMG"
truncate -s "${total_mib}M" "$IMG"
sgdisk -o \
    -n 1:2048:+${EFI_SIZE_MIB}M -t 1:EF00 -c 1:AKARI-EFI \
    -n 2:0:+${ROOT_SIZE_MIB}M -t 2:8300 -c 2:AKARI-ROOT \
    "$IMG"
sgdisk -p "$IMG"
start2=$(sgdisk -i 2 "$IMG" | awk '/First sector/ {print $3}')
[ "$start2" = "$(( (1 + EFI_SIZE_MIB) * 2048 ))" ] || { echo "unexpected partition 2 start: $start2"; exit 1; }
dd if="$WORK/efi.vfat" of="$IMG" bs=1M seek=1 conv=notrunc,sparse status=none
dd if="$WORK/root.ext4" of="$IMG" bs=1M seek=$((1 + EFI_SIZE_MIB)) conv=notrunc,sparse status=none

echo "== compressing"
rm -f "$IMG.xz"
xz -T0 -3 -k "$IMG"
sha256sum "$IMG.xz" | tee "$IMG.xz.sha256"
ls -la "$OUT"
sudo rm -rf "$WORK"
