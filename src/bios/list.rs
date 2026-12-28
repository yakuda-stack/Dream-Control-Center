use serde_json::{Value, json};

use super::report::Own;
use super::vendor::{self, Found};
use super::{Release, State, web};
use crate::board::{Board, Vendor};
use crate::root::file_name;

const BUILT_IN: &str = include_str!("../../bios-list.json");
const ADDRESS: &str =
    "https://raw.githubusercontent.com/yakuda-stack/Dream-Control-Center/main/bios-list.json";
const ADDRESS_DOMAIN: &str = "githubusercontent.com";

pub fn look_up(board: &Board) -> Option<Found> {
    let current = web::text(ADDRESS, ADDRESS_DOMAIN).ok();
    current
        .and_then(|text| find(board, &text))
        .or_else(|| find(board, BUILT_IN))
}

pub fn entry(board: &Board, own: Option<&Own>) -> Value {
    let (version, url) = match own {
        Some(own) if board.vendor == Vendor::Msi => {
            let version = file_name(own.image)
                .rsplit_once('.')
                .map(|(_, tail)| vendor::as_installed(tail))
                .unwrap_or_default();
            let name = original_name(&file_name(own.archive));
            let url = format!("https://download.msi.com/bos_exe/mb/{name}");
            (version, url)
        }
        _ => (String::new(), String::new()),
    };
    json!({
        "vendor": board.vendor_name,
        "model": board.model,
        "code": board.code,
        "revision": board.revision,
        "version": version,
        "date": "",
        "url": url,
        "sha256": own.map_or("", |own| own.sha256),
        "reported": "",
    })
}

fn original_name(name: &str) -> String {
    let Some((stem, extension)) = name.rsplit_once('.') else {
        return name.to_string();
    };
    let stem = match stem.rsplit_once('(') {
        Some((start, number))
            if number
                .strip_suffix(')')
                .is_some_and(|number| number.chars().all(|c| c.is_ascii_digit())) =>
        {
            start.trim_end()
        }
        _ => stem,
    };
    format!("{stem}.{extension}")
}

fn find(board: &Board, text: &str) -> Option<Found> {
    let json: Value = serde_json::from_str(text).ok()?;
    let entry = json
        .as_array()?
        .iter()
        .filter(|entry| fits(board, entry))
        .max_by_key(|entry| field(entry, "date").to_string())?;
    let latest = Release {
        version: field(entry, "version").to_string(),
        date: field(entry, "date").to_string(),
        url: field(entry, "url").to_string(),
        sha256: vendor::sha256(field(entry, "sha256"))?,
        notes: String::new(),
    };
    let state = if vendor::comparable(&latest.version) == vendor::comparable(&board.bios_version) {
        State::Current
    } else if older(board, &latest) {
        return None;
    } else {
        State::Newer
    };
    Some(Found {
        latest,
        state,
        reported: field(entry, "reported").to_string(),
    })
}

fn older(board: &Board, listed: &Release) -> bool {
    if board.vendor == Vendor::Msi {
        vendor::comparable(&listed.version) < vendor::comparable(&board.bios_version)
    } else {
        listed.date < board.bios_date
    }
}

fn fits(board: &Board, entry: &Value) -> bool {
    let same = |name: &str, own: &str| field(entry, name).eq_ignore_ascii_case(own.trim());
    let revision = field(entry, "revision");
    let revision_fits = if board.vendor == Vendor::Gigabyte {
        !revision.is_empty() && revision == board.revision
    } else {
        true
    };
    !board.model.is_empty()
        && !field(entry, "version").is_empty()
        && same("vendor", &board.vendor_name)
        && same("model", &board.model)
        && same("code", &board.code)
        && revision_fits
        && (board.vendor != Vendor::Msi
            || vendor::line_of(field(entry, "version")) == vendor::line_of(&board.bios_version))
}

fn field<'a>(entry: &'a Value, name: &str) -> &'a str {
    entry[name].as_str().unwrap_or_default().trim()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bios::image::{self, Fit};
    use crate::bios::vendor::tests::board;
    use crate::bios::web::belongs_to;

    fn tomahawk(bios: &str) -> Board {
        let mut own = board(Vendor::Msi, "MAG X870 TOMAHAWK WIFI", "7E51", bios);
        own.vendor_name = "MSI".into();
        own
    }

    #[test]
    fn every_entry_is_complete() {
        let json: Value = serde_json::from_str(BUILT_IN).unwrap();
        for entry in json.as_array().unwrap() {
            let name = field(entry, "model");
            for needed in ["vendor", "model", "version", "date", "reported"] {
                assert!(!field(entry, needed).is_empty(), "{name}: {needed}");
            }
            let hash = field(entry, "sha256");
            assert_eq!(vendor::sha256(hash).as_deref(), Some(hash), "{name}");
            let host = field(entry, "url")
                .strip_prefix("https://")
                .and_then(|rest| rest.split('/').next())
                .unwrap_or_default();
            let known = ["msi.com", "asus.com", "gigabyte.com", "asrock.com"];
            assert!(
                known.iter().any(|domain| belongs_to(host, domain)),
                "{name}: {host}"
            );
        }
    }

    #[test]
    #[ignore = "downloads every file in the list"]
    fn every_download_works() {
        let json: Value = serde_json::from_str(BUILT_IN).unwrap();
        let mut failed = Vec::new();
        for entry in json.as_array().unwrap() {
            let (model, version) = (field(entry, "model"), field(entry, "version"));
            let own = board(Vendor::Msi, model, field(entry, "code"), version);
            let folder = tempfile::tempdir().unwrap();
            let archive = folder.path().join("bios.zip");
            let result = web::download(
                field(entry, "url"),
                "msi.com",
                field(entry, "sha256"),
                &archive,
                |_| {},
            )
            .and_then(|()| image::prepare(&archive, folder.path(), &own));
            println!("{model} {version}: {result:?}");
            if !result.is_ok_and(|image| image.fit == Fit::Yes) {
                failed.push(model.to_string());
            }
        }
        assert!(failed.is_empty(), "{failed:?}");
    }

    #[test]
    fn finds_only_the_exact_board() {
        let found = find(&tomahawk("1.A70"), BUILT_IN).unwrap();
        assert_eq!(found.state, State::Newer);
        let current = find(&tomahawk(&found.latest.version), BUILT_IN).unwrap();
        assert_eq!(current.state, State::Current);
        assert!(find(&tomahawk("1.C10"), BUILT_IN).is_none());
        assert!(find(&tomahawk("2.A10"), BUILT_IN).is_none());
        let mut other = tomahawk("1.A70");
        other.model = "MAG X870E TOMAHAWK WIFI".into();
        assert!(find(&other, BUILT_IN).is_none());
    }

    #[test]
    fn needs_the_revision_for_gigabyte() {
        let text = json!([{"vendor": "Gigabyte", "model": "B650 AORUS ELITE AX", "code": "",
            "revision": "1.0", "version": "F33", "date": "2026-10-01",
            "url": "https://download.gigabyte.com/a.zip", "sha256": "a".repeat(64),
            "reported": "2026-12-28"}])
        .to_string();
        let mut own = board(Vendor::Gigabyte, "B650 AORUS ELITE AX", "", "F5");
        own.vendor_name = "Gigabyte".into();
        own.revision = "x.x".into();
        assert!(find(&own, &text).is_none());
        own.revision = "1.0".into();
        assert_eq!(find(&own, &text).unwrap().state, State::Newer);
    }

    #[test]
    fn restores_the_original_file_name() {
        assert_eq!(original_name("7E51v1A94 (1).zip"), "7E51v1A94.zip");
        assert_eq!(original_name("7E51v1A94(Beta).zip"), "7E51v1A94(Beta).zip");
    }
}
