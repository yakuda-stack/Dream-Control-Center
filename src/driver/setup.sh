action=$1
sys=$2
etc=$3
service=$4
package=nct6687d-dkms-git
load_file=$etc/modules-load.d/dream-control-center.conf
option_file=$etc/modprobe.d/dream-control-center.conf
export LC_ALL=C
umask 022
exec 2>&1

step() { echo "@step $1"; }
finish() { echo "@result $1"; exit 0; }

chips() {
    for dir in "$sys"/sys/class/hwmon/hwmon*; do
        case $(cat "$dir/name" 2>/dev/null) in
            ''|amdgpu|nouveau|i915|xe) continue ;;
        esac
        ls "$dir"/fan*_input >/dev/null 2>&1 && echo "$dir"
    done
}

controllable() {
    for dir in $(chips); do
        for pwm in "$dir"/pwm[1-9] "$dir"/pwm[1-9][0-9]; do
            [ -e "$pwm" ] || continue
            case $(stat -c %A "$pwm") in -?w*) echo "$pwm" ;; esac
        done
    done
}

search() {
    step search
    mkdir -p "$etc/modules-load.d"
    for module in nct6775 it87 nct6683; do
        echo "modprobe $module"
        modprobe "$module" || continue
        sleep 1
        [ -n "$(chips)" ] || continue
        if [ -n "$(controllable)" ]; then
            echo "$module" > "$load_file"
            finish ready
        fi
        finish readonly
    done
    finish nothing
}

fresh_load() {
    modprobe -r nct6687 2>/dev/null
    modprobe -r nct6683 2>/dev/null
    modprobe nct6687 || return 1
    sleep 1
    [ -n "$(controllable)" ]
}

undo() {
    rm -f "$load_file" "$option_file"
    modprobe -r nct6687 2>/dev/null
    modprobe nct6683 2>/dev/null
}

install_driver() {
    user=$(id -nu "$PKEXEC_UID") || finish failed
    home=$(getent passwd "$user" | cut -d: -f6)
    modules=$sys/usr/lib/modules
    [ -d "$modules/$(uname -r)" ] || finish reboot

    step packages
    headers=
    for file in "$modules"/*/pkgbase; do
        [ -e "$file" ] || continue
        name=$(cat "$file")-headers
        pacman -Si "$name" >/dev/null 2>&1 && headers="$headers $name"
    done
    pacman -S --needed --noconfirm base-devel git dkms $headers || finish failed
    [ -e "$modules/$(uname -r)/build" ] || finish headers

    if pacman -Si "$package" >/dev/null 2>&1; then
        step install
        pacman -S --needed --noconfirm "$package" || finish failed
    else
        step build
        work=$(runuser -u "$user" -- mktemp -d /tmp/dream-control-center.XXXXXX) || finish failed
        as_user() { runuser -u "$user" -- env HOME="$home" sh -c 'cd "$1" && shift && exec "$@"' sh "$work" "$@"; }
        as_user git clone "https://aur.archlinux.org/$package.git" . || finish failed
        as_user makepkg --nodeps --noconfirm || finish failed
        file=$(as_user makepkg --packagelist | grep -v -- '-debug-' | head -n 1)
        [ -e "$file" ] || finish failed
        step install
        pacman -U --needed --noconfirm "$file" || finish failed
    fi

    step load
    mkdir -p "$etc/modules-load.d" "$etc/modprobe.d"
    echo nct6687 > "$load_file"
    echo 'blacklist nct6683' > "$option_file"
    if ! fresh_load; then
        dmesg | grep -iE 'nct668|lockdown|module verification' | tail -n 5
        undo
        finish unloaded
    fi
}

restore() {
    [ -n "$saved" ] || return
    for entry in $saved; do
        pwm=${entry%=*}
        echo "${entry##*=}" > "${pwm}_enable"
    done
    saved=
    [ -n "$was_active" ] && systemctl start "$service"
}

test_fans() {
    step test
    saved=
    was_active=
    fans=
    if systemctl is-active --quiet "$service"; then
        was_active=yes
        systemctl stop "$service"
        sleep 1
    fi
    trap restore EXIT
    trap 'exit 1' INT TERM HUP
    for pwm in $(controllable); do
        base=$(dirname "$pwm")/fan${pwm##*pwm}
        grep -qi pump "${base}_label" 2>/dev/null && continue
        [ "$(cat "${base}_input" 2>/dev/null || echo 0)" -gt 0 ] || continue
        saved="$saved $pwm=$(cat "${pwm}_enable")"
        fans="$fans $pwm"
    done
    [ -n "$fans" ] || finish nofans
    for pwm in $fans; do echo 1 > "${pwm}_enable"; echo 115 > "$pwm"; done
    sleep 7
    slow=
    for pwm in $fans; do slow="$slow $(cat "$(dirname "$pwm")/fan${pwm##*pwm}_input")"; done
    for pwm in $fans; do echo 255 > "$pwm"; done
    sleep 7
    answer=silent
    set -- $slow
    for pwm in $fans; do
        fast=$(cat "$(dirname "$pwm")/fan${pwm##*pwm}_input")
        echo "@fan $1 $fast"
        [ $((fast * 100)) -gt $(($1 * 115)) ] && [ "$fast" -gt $(($1 + 60)) ] && answer=works
        shift
    done
    if [ -n "$boosted" ] && [ "$answer" = silent ]; then
        for pwm in $fans; do echo 2 > "${pwm}_enable"; done
        sed -i '/msi_fan_brute_force/d' "$option_file"
        fresh_load
        answer=useless
    fi
    finish "$answer"
}

boost() {
    step load
    systemctl is-active --quiet "$service" && systemctl stop "$service" && restart_service=yes
    mkdir -p "$etc/modprobe.d"
    grep -q '^blacklist nct6683' "$option_file" 2>/dev/null || echo 'blacklist nct6683' >> "$option_file"
    grep -q msi_fan_brute_force "$option_file" || echo 'options nct6687 msi_fan_brute_force=1' >> "$option_file"
    fresh_load || { sed -i '/msi_fan_brute_force/d' "$option_file"; fresh_load; finish unloaded; }
    [ -n "$restart_service" ] && systemctl start "$service"
    boosted=yes
}

case $action in
    search) search ;;
    install) install_driver; test_fans ;;
    boost) boost; test_fans ;;
    test) test_fans ;;
esac
