# On the first console, start the Akari screen (X + kiosk browser).
if [ -z "${DISPLAY:-}" ] && [ "$(tty)" = /dev/tty1 ]; then
    mkdir -p "$HOME/.local/share"
    exec startx /usr/lib/akari/xsession -- -nolisten tcp -keeptty vt1 > "$HOME/.local/share/akari-x.log" 2>&1
fi
