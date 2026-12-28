use crate::root::Root;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vendor {
    Msi,
    Asus,
    Gigabyte,
    AsRock,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Board {
    pub vendor: Vendor,
    pub vendor_name: String,
    pub model: String,
    pub code: String,
    pub revision: String,
    pub bios_version: String,
    pub bios_date: String,
}

pub fn detect(root: &Root) -> Board {
    let field = |name: &str| {
        root.text(&format!("sys/class/dmi/id/{name}"))
            .unwrap_or_default()
    };
    let raw_vendor = field("board_vendor");
    let raw_name = field("board_name");
    let vendor = vendor_from(&raw_vendor);
    Board {
        vendor,
        vendor_name: display_vendor(vendor, &raw_vendor),
        model: clean_model(&raw_name),
        code: msi_code(&raw_name),
        revision: field("board_version"),
        bios_version: field("bios_version"),
        bios_date: iso_date(&field("bios_date")),
    }
}

fn vendor_from(raw: &str) -> Vendor {
    let raw = raw.to_lowercase();
    if raw.contains("micro-star") || raw.starts_with("msi") {
        Vendor::Msi
    } else if raw.contains("asustek") {
        Vendor::Asus
    } else if raw.contains("gigabyte") {
        Vendor::Gigabyte
    } else if raw.contains("asrock") {
        Vendor::AsRock
    } else {
        Vendor::Other
    }
}

fn display_vendor(vendor: Vendor, raw: &str) -> String {
    match vendor {
        Vendor::Msi => "MSI".into(),
        Vendor::Asus => "ASUS".into(),
        Vendor::Gigabyte => "Gigabyte".into(),
        Vendor::AsRock => "ASRock".into(),
        Vendor::Other => raw.to_string(),
    }
}

fn clean_model(raw: &str) -> String {
    match raw.rfind(" (MS-") {
        Some(position) if raw.ends_with(')') => raw[..position].to_string(),
        _ => raw.to_string(),
    }
}

fn msi_code(raw: &str) -> String {
    raw.rsplit_once("(MS-")
        .and_then(|(_, code)| code.strip_suffix(')'))
        .filter(|code| code.len() == 4 && code.chars().all(|c| c.is_ascii_alphanumeric()))
        .map(str::to_uppercase)
        .unwrap_or_default()
}

fn iso_date(raw: &str) -> String {
    let parts: Vec<&str> = raw.split('/').collect();
    match parts.as_slice() {
        [month, day, year] => format!("{year}-{month}-{day}"),
        _ => raw.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_vendors() {
        assert_eq!(
            vendor_from("Micro-Star International Co., Ltd."),
            Vendor::Msi
        );
        assert_eq!(vendor_from("ASUSTeK COMPUTER INC."), Vendor::Asus);
        assert_eq!(
            vendor_from("Gigabyte Technology Co., Ltd."),
            Vendor::Gigabyte
        );
        assert_eq!(vendor_from("ASRock"), Vendor::AsRock);
        assert_eq!(vendor_from("Biostar"), Vendor::Other);
    }

    #[test]
    fn removes_msi_code_only() {
        assert_eq!(
            clean_model("MAG X870 TOMAHAWK WIFI (MS-7E51)"),
            "MAG X870 TOMAHAWK WIFI"
        );
        assert_eq!(clean_model("PRIME B650 (REV 2)"), "PRIME B650 (REV 2)");
    }

    #[test]
    fn reads_msi_code() {
        assert_eq!(msi_code("MAG X870 TOMAHAWK WIFI (MS-7E51)"), "7E51");
        assert_eq!(msi_code("PRIME B650 (REV 2)"), "");
    }

    #[test]
    fn converts_date() {
        assert_eq!(iso_date("10/21/2026"), "2026-10-21");
        assert_eq!(iso_date(""), "");
    }
}
