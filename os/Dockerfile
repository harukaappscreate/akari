# Akari root filesystem — Ubuntu 26.04 LTS plus Akari's own system layer.
# Built by os/build-image.sh after out/ has been filled with:
#   out/core/akari-core        (Rust)
#   out/native/*.so            (C + llama.cpp)
#   out/native/cuda-runtime-packages, llama-version, cuda-version
#   ui/dist                    (Three.js desktop)
# Nothing from NVIDIA is put in here: the driver and the CUDA runtime are
# downloaded from Ubuntu's archive by the PC itself on first boot.
FROM ubuntu:26.04

ARG DEBIAN_FRONTEND=noninteractive
SHELL ["/bin/bash", "-o", "pipefail", "-c"]

# the container image is "minimized"; a real system wants docs, locales, etc.
RUN rm -f /etc/dpkg/dpkg.cfg.d/excludes /etc/apt/apt.conf.d/docker-*
COPY os/rootfs/etc/apt/sources.list.d/ubuntu.sources /etc/apt/sources.list.d/ubuntu.sources

# Firefox as a regular .deb from Mozilla (Ubuntu's own package is a snap)
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl gnupg \
 && install -d -m 0755 /etc/apt/keyrings \
 && curl -fsSL https://packages.mozilla.org/apt/repo-signing-key.gpg -o /etc/apt/keyrings/packages.mozilla.org.asc \
 && echo "deb [signed-by=/etc/apt/keyrings/packages.mozilla.org.asc] https://packages.mozilla.org/apt mozilla main" > /etc/apt/sources.list.d/mozilla.list \
 && printf 'Package: *\nPin: origin packages.mozilla.org\nPin-Priority: 1000\n' > /etc/apt/preferences.d/mozilla

COPY os/packages.txt /tmp/packages.txt
RUN apt-get update \
 && grep -vE '^\s*(#|$)' /tmp/packages.txt | xargs apt-get install -y --no-install-recommends \
 && apt-get clean && rm -f /tmp/packages.txt

# Signed boot chain for Secure Boot: Microsoft-signed shim -> Canonical-signed GRUB
# -> Canonical-signed kernel. Only the .efi files are taken (no grub-install).
RUN mkdir -p /tmp/efi /usr/lib/akari/efi && cd /tmp/efi \
 && apt-get download shim-signed grub-efi-amd64-signed \
 && for d in ./*.deb; do dpkg-deb -x "$d" /tmp/efi/x; done \
 && shim="" \
 && for f in shimx64.efi.signed.latest shimx64.efi.signed shimx64.efi.dualsigned; do \
      if [ -f "/tmp/efi/x/usr/lib/shim/$f" ]; then shim="/tmp/efi/x/usr/lib/shim/$f"; break; fi; done \
 && if [ -z "$shim" ]; then shim=$(ls /tmp/efi/x/usr/lib/shim/shimx64.efi.*signed* | head -1); fi \
 && ls -la /tmp/efi/x/usr/lib/shim/ && echo "shim: $shim" \
 && cp "$shim" /usr/lib/akari/efi/shimx64.efi \
 && (cp "$(ls /tmp/efi/x/usr/lib/shim/mmx64.efi* | head -1)" /usr/lib/akari/efi/mmx64.efi || true) \
 && cp /tmp/efi/x/usr/lib/grub/x86_64-efi-signed/grubx64.efi.signed /usr/lib/akari/efi/grubx64.efi \
 && ls -la /usr/lib/akari/efi && rm -rf /tmp/efi

# Japanese locale, Tokyo time, JIS keyboard
RUN sed -i -E 's/^# *(ja_JP.UTF-8|en_US.UTF-8)/\1/' /etc/locale.gen \
 && locale-gen \
 && ln -sf /usr/share/zoneinfo/Asia/Tokyo /etc/localtime && echo Asia/Tokyo > /etc/timezone

# the user the screen runs as (the container image ships a default "ubuntu" user on uid 1000)
RUN (userdel -r ubuntu 2>/dev/null || true) \
 && groupadd -f render && groupadd -f input && groupadd -f video \
 && useradd -m -u 1000 -U -G video,render,input -s /bin/bash akari \
 && passwd -l akari && passwd -l root

COPY os/rootfs/ /
COPY --chown=1000:1000 os/rootfs/home/akari/ /home/akari/
COPY out/core/akari-core /usr/lib/akari/akari-core
COPY out/native/ /usr/lib/akari/
COPY ui/dist/ /usr/share/akari/ui/
COPY LICENSE THIRD_PARTY_NOTICES.md /usr/share/doc/akari/

RUN chmod 0755 /usr/lib/akari/akari-core /usr/lib/akari/akari-core-run /usr/lib/akari/akari-data \
               /usr/lib/akari/akari-setup /usr/lib/akari/akari-logs /usr/lib/akari/xsession /usr/lib/akari/status.sh \
               /usr/lib/akari/akari-power /usr/lib/akari/akari-update \
 && chmod 0440 /etc/sudoers.d/akari \
 && chmod 0755 /home/akari && chown -R 1000:1000 /home/akari \
 && mkdir -p /data /var/lib/akari
RUN systemctl enable akari-data.service akari-setup.service akari-core.service akari-logs.timer akari-logs-final.service \
                     systemd-networkd.service systemd-resolved.service systemd-timesyncd.service getty@tty1.service
RUN for u in apt-daily.timer apt-daily-upgrade.timer apt-daily.service apt-daily-upgrade.service \
             systemd-networkd-wait-online.service motd-news.timer unattended-upgrades.service; do \
      systemctl mask "$u" || true; done \
 && systemctl set-default multi-user.target

# the initramfs must find the USB stick early (usb-storage / uas / xhci are in MODULES=most)
RUN (update-initramfs -u -k all || update-initramfs -c -k all) \
 && ls -la /boot \
 && rm -rf /var/lib/apt/lists/* /var/cache/apt/*.bin /tmp/* \
 && : > /etc/machine-id
