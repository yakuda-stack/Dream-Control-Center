# Dream Control Center

**Easy fan control and BIOS update helper for Linux.**
A simple alternative to tools like MSI Center, for people who just want it to work. Rust + Slint, English and German.

> Early version (0.1.0): fan control is new and only tested on a few boards. Keep an eye on your temperatures at first.

## Features

- Detects your mainboard and BIOS version (any vendor)
- Shows load and temperature of processor, graphics card and memory
- Shows mainboard fans and temperatures with readable names
- Finds out if a fan driver is missing and sets it up (Arch-based systems, commands for others)
- Fan test that checks whether your fans really react
- Warns you if another program (such as CoolerControl) controls the fans, and can stop it until the next restart or permanently
- Settings list all programs it stopped, so you can start or release them again, for example before uninstalling
- Unknown fan program? Pick it from the list of running services
- Fan profiles Quiet, Normal, Fast, or your own curve for each fan: drag points, right-click to add or remove them
- Fan groups: several fans share one curve
- Hide connectors without a fan
- Fans can follow the processor, the graphics card, the mainboard, the hotter of any two of them, or any other sensors in your PC
- Runs in the system tray if you like
- Fans keep following the curve without an open window (small system service, set up with one password prompt)
- BIOS update helper: finds the newest BIOS for your board, downloads and checks it (MSI and ASUS), copies it to a USB stick (and formats the stick to FAT32 if needed, only after you confirm) and restarts into the BIOS. If a vendor does not allow that, it opens the vendor page and recognises the finished file in your download folder. It never flashes from Linux
- Shared BIOS list ([bios-list.json](bios-list.json)) for vendors that block the automatic search; missing boards, new versions and broken downloads can be reported from the app, with or without a GitHub account
- Safe by default: full speed from 95 °C, minimum speeds, pump stays with the BIOS, and the BIOS takes over if anything fails

Planned: updates for system and drivers, RGB lighting, profile import/export. See [build.md](build.md).

## Build

You need a current Rust.

```bash
cargo run --release
```

For a menu entry and the right window icon under Wayland, run this once after building (`remove` as an argument undoes it):

```bash
sh packaging/desktop-entry.sh
```

## Help with testing

Your board isn't shown correctly? Please open an issue with the output of this command. It contains no serial numbers.

```bash
dream-control-center --report
```

## Internet access

Only the BIOS page goes online: opening it asks MSI or ASUS for the newest version, using your mainboard name. If there is no answer, it loads the BIOS list from GitHub. Reports (mainboard, BIOS version, link, checksum and the error, no name or serial number) go through a Cloudflare relay to the project Discord. They are only sent when you press the button or turn on automatic reports.

## Note

This project is developed with the help of Claude (AI). It is not affiliated with MSI or any other mainboard vendor.

License: [GPL-3.0-or-later](LICENSE)
