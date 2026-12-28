disk=$1
size=$2
serial=$3

CHANGED=3
BUSY=4
TOOLS=5

value() {
    lsblk -dnb -o "$1" "$disk" 2>/dev/null | tr -d ' \n'
}

for tool in lsblk wipefs sfdisk mkfs.vfat; do
    command -v "$tool" >/dev/null || exit $TOOLS
done

[ "$(value TYPE)" = disk ] || exit $CHANGED
[ "$(value TRAN)" = usb ] || exit $CHANGED
[ "$(value SIZE)" = "$size" ] || exit $CHANGED
[ "$(value SERIAL)" = "$(printf %s "$serial" | tr -d ' ')" ] || exit $CHANGED

lsblk -nr -o TYPE "$disk" | grep -qvxE 'disk|part' && exit $BUSY
lsblk -nr -o MOUNTPOINT "$disk" | grep -qE '^(/$|/boot|/efi|/home|/usr|/var|\[SWAP\])' && exit $BUSY

lsblk -nrp -o NAME,MOUNTPOINT "$disk" | while read -r name mount; do
    [ -z "$mount" ] || umount "$name" || exit 1
done || exit $BUSY

lsblk -nrp -o NAME,TYPE "$disk" | while read -r name type; do
    [ "$type" != part ] || wipefs -aq "$name" || exit 1
done || exit $BUSY

printf 'type=c\n' | sfdisk --quiet --wipe always --label dos "$disk" || exit 1

part=
for try in 1 2 3 4 5 6 7 8 9 10; do
    command -v udevadm >/dev/null && udevadm settle --timeout=3
    part=$(lsblk -nrp -o NAME,TYPE "$disk" | awk '$2 == "part" { print $1; exit }')
    [ -n "$part" ] && [ -b "$part" ] && break
    part=
    command -v partx >/dev/null && partx -u "$disk" 2>/dev/null
    sleep 0.5
done
[ -n "$part" ] || exit 1

mkfs.vfat -F 32 -n BIOS "$part" >/dev/null || exit 1
sync
command -v udevadm >/dev/null && udevadm trigger --action=change "$part" && udevadm settle --timeout=5
exit 0
