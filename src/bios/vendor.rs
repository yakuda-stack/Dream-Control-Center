use serde_json::Value;

use super::{Problem, Release, State, list, web};
use crate::board::{Board, Vendor};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub latest: Release,
    pub state: State,
    pub reported: String,
}

pub fn domain(vendor: Vendor) -> Option<&'static str> {
    match vendor {
        Vendor::Msi => Some("msi.com"),
        Vendor::Asus => Some("asus.com"),
        Vendor::Gigabyte | Vendor::AsRock | Vendor::Other => None,
    }
}

pub fn download_domain(vendor: Vendor) -> Option<&'static str> {
    match vendor {
        Vendor::Gigabyte => Some("gigabyte.com"),
        Vendor::AsRock => Some("asrock.com"),
        _ => domain(vendor),
    }
}

pub fn tool(vendor: Vendor) -> &'static str {
    match vendor {
        Vendor::Msi => "M-Flash",
        Vendor::Asus => "EZ Flash",
        Vendor::Gigabyte => "Q-Flash",
        Vendor::AsRock => "Instant Flash",
        Vendor::Other => "",
    }
}

pub fn page(board: &Board, cpu: &str) -> String {
    let model = board.model.as_str();
    match board.vendor {
        _ if model.is_empty() => search(board),
        Vendor::Msi if !board.code.is_empty() => {
            format!("https://www.msi.com/Motherboard/{}/support", slug(model))
        }
        Vendor::Asus => format!(
            "https://www.asus.com/supportonly/{}/helpdesk_bios/",
            encode(&model.to_lowercase())
        ),
        Vendor::Gigabyte => match revision(&board.revision) {
            Some(revision) => format!(
                "https://www.gigabyte.com/Motherboard/{}-rev-{revision}/support",
                slug(model)
            ),
            None => "https://www.gigabyte.com/Support/Consumer/Download".into(),
        },
        Vendor::AsRock => format!(
            "https://www.asrock.com/mb/{}/{}/index.asp#BIOS",
            if cpu.contains("AMD") { "AMD" } else { "Intel" },
            encode(&model.replace('/', ""))
        ),
        Vendor::Msi | Vendor::Other => search(board),
    }
}

pub fn look_up(board: &Board) -> Result<Found, Problem> {
    match ask_vendor(board) {
        Err(problem @ (Problem::Refused | Problem::NotListed)) => {
            list::look_up(board).ok_or(problem)
        }
        answer => answer,
    }
}

fn ask_vendor(board: &Board) -> Result<Found, Problem> {
    let domain = domain(board.vendor).ok_or(Problem::NotListed)?;
    let url = match board.vendor {
        Vendor::Msi if !board.code.is_empty() => format!(
            "https://www.msi.com/api/v1/product/support/panel?product={}&type=bios",
            encode(&slug(&board.model))
        ),
        Vendor::Asus if !board.model.is_empty() => format!(
            "https://www.asus.com/support/webapi/ProductV2/GetPDBIOS?website=global&cpu=&model={}",
            encode(&board.model)
        ),
        _ => return Err(Problem::NotListed),
    };
    evaluate(board, &web::text(&url, domain)?)
}

fn evaluate(board: &Board, text: &str) -> Result<Found, Problem> {
    let json: Value = serde_json::from_str(text).map_err(|_| Problem::Refused)?;
    let mut releases = match board.vendor {
        Vendor::Msi => msi(board, &json),
        Vendor::Asus => asus(board, &json),
        _ => Vec::new(),
    };
    releases.sort_by(|a, b| b.date.cmp(&a.date));
    let latest = releases.first().ok_or(Problem::NotListed)?.clone();
    let installed = comparable(&board.bios_version);
    let position = releases
        .iter()
        .position(|release| comparable(&release.version) == installed);
    let state = match position {
        Some(0) => State::Current,
        Some(_) => State::Newer,
        None => State::Unknown,
    };
    Ok(Found {
        latest,
        state,
        reported: String::new(),
    })
}

fn msi(board: &Board, json: &Value) -> Vec<Release> {
    let Some(groups) = json["result"]["downloads"].as_object() else {
        return Vec::new();
    };
    let line = line_of(&board.bios_version);
    groups
        .iter()
        .filter(|(name, _)| name.contains("BIOS"))
        .filter_map(|(_, entries)| entries.as_array())
        .flatten()
        .filter_map(|entry| {
            let field = |name: &str| entry[name].as_str().unwrap_or_default();
            let version = field("download_version");
            let url = field("download_url");
            let beta = [version, field("download_title")]
                .iter()
                .any(|text| text.to_lowercase().contains("beta"));
            let (code, rest) = version.split_once('v')?;
            let file = url.rsplit('/').next()?.to_uppercase();
            let fits = code.eq_ignore_ascii_case(&board.code)
                && file.starts_with(&board.code)
                && (line.is_none() || line == line_of(rest));
            (fits && !beta).then_some(())?;
            Some(Release {
                version: as_installed(rest),
                date: field("download_release").to_string(),
                url: url.to_string(),
                sha256: sha256(field("download_sha256"))?,
                notes: plain(field("download_description")),
            })
        })
        .collect()
}

fn asus(board: &Board, json: &Value) -> Vec<Release> {
    let result = &json["Result"];
    let same_model = result["Model"]
        .as_str()
        .is_some_and(|model| model.trim().eq_ignore_ascii_case(board.model.trim()));
    if !same_model {
        return Vec::new();
    }
    result["Obj"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|group| group["Name"].as_str() == Some("BIOS"))
        .filter_map(|group| group["Files"].as_array())
        .flatten()
        .filter_map(|entry| {
            let field = |name: &str| entry[name].as_str().unwrap_or_default();
            let released = field("IsRelease") == "1" || entry["IsRelease"].as_u64() == Some(1);
            released.then_some(())?;
            let path = entry["DownloadUrl"]["Global"].as_str()?;
            let path = path.split('?').next()?;
            Some(Release {
                version: field("Version").to_string(),
                date: field("ReleaseDate").replace('/', "-"),
                url: if path.starts_with('/') {
                    format!("https://dlcdnets.asus.com{path}")
                } else {
                    path.to_string()
                },
                sha256: sha256(field("sha256"))?,
                notes: plain(field("Description")),
            })
        })
        .collect()
}

pub fn as_installed(tail: &str) -> String {
    let tail = tail.trim();
    match tail.char_indices().nth(1) {
        Some((position, _)) if !tail.contains('.') => {
            format!("{}.{}", &tail[..position], &tail[position..])
        }
        _ => tail.to_string(),
    }
}

pub fn line_of(version: &str) -> Option<char> {
    version
        .trim()
        .chars()
        .next()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
}

pub fn comparable(version: &str) -> String {
    let compact: String = version
        .to_uppercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    if version.contains('.') {
        compact.trim_end_matches('0').to_string()
    } else {
        compact.trim_start_matches('0').to_string()
    }
}

pub fn sha256(raw: &str) -> Option<String> {
    raw.split(|c: char| !c.is_ascii_hexdigit())
        .find(|part| part.len() == 64)
        .map(str::to_lowercase)
}

fn plain(html: &str) -> String {
    let mut text = String::new();
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        text.push_str(&rest[..start]);
        let Some(length) = rest[start..].find('>') else {
            rest = "";
            break;
        };
        let tag = rest[start + 1..start + length].to_lowercase();
        if tag.starts_with("br") || tag.starts_with("/p") || tag.starts_with("/div") {
            text.push('\n');
        } else if tag == "li" || tag.starts_with("li ") {
            text.push_str("\n- ");
        }
        rest = &rest[start + length + 1..];
    }
    text.push_str(rest);
    let text = text
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn revision(raw: &str) -> Option<String> {
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    let valid = raw
        .chars()
        .all(|c| c.is_ascii_digit() || c == '.' || c == ' ')
        && raw.contains('.');
    (valid && digits.len() == 2).then_some(digits)
}

fn slug(model: &str) -> String {
    model.split_whitespace().collect::<Vec<_>>().join("-")
}

fn search(board: &Board) -> String {
    format!(
        "https://duckduckgo.com/?q={}",
        encode(&format!(
            "{} {} BIOS download",
            board.vendor_name, board.model
        ))
    )
}

pub fn encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    pub fn board(vendor: Vendor, model: &str, code: &str, bios: &str) -> Board {
        Board {
            vendor,
            vendor_name: String::new(),
            model: model.into(),
            code: code.into(),
            revision: String::new(),
            bios_version: bios.into(),
            bios_date: String::new(),
        }
    }

    fn msi_entry(version: &str, file: &str, date: &str) -> Value {
        json!({
            "download_version": version,
            "download_title": "",
            "download_url": format!("https://download.msi.com/bos_exe/mb/{file}"),
            "download_release": date,
            "download_sha256": format!("SHA-256:{}<br>", "a".repeat(64)),
            "download_description": "- One<br>- Two &amp; three",
        })
    }

    fn msi_text(entries: Vec<Value>) -> String {
        json!({"status": {"code": 200}, "result": {"downloads": {
            "AMI BIOS": entries, "type_title": ["AMI BIOS"], "os": []
        }}})
        .to_string()
    }

    fn tomahawk(bios: &str) -> Board {
        board(Vendor::Msi, "MAG X870 TOMAHAWK WIFI", "7E51", bios)
    }

    fn tomahawk_list() -> String {
        msi_text(vec![
            msi_entry("7E51v1A94", "7E51v1A94.zip", "2026-12-02"),
            msi_entry("7E51v1A90", "7E51v1A9.zip", "2026-05-01"),
            msi_entry("7E51v1A95(Beta version)", "7E51v1A95.zip", "2026-12-20"),
            msi_entry("7D75v1R3", "7D75v1R3.zip", "2026-12-24"),
        ])
    }

    #[test]
    fn finds_the_newest_msi_release_for_this_board() {
        let found = evaluate(&tomahawk("1.A90"), &tomahawk_list()).unwrap();
        assert_eq!(found.state, State::Newer);
        assert_eq!(found.latest.version, "1.A94");
        assert_eq!(found.latest.sha256, "a".repeat(64));
        assert_eq!(found.latest.notes, "- One\n- Two & three");
    }

    #[test]
    fn knows_when_msi_is_current_or_unclear() {
        let current = evaluate(&tomahawk("1.A94"), &tomahawk_list()).unwrap();
        assert_eq!(current.state, State::Current);
        let unclear = evaluate(&tomahawk("1.A99"), &tomahawk_list()).unwrap();
        assert_eq!(unclear.state, State::Unknown);
    }

    #[test]
    fn keeps_msi_boards_with_the_same_code_apart() {
        let list = msi_text(vec![msi_entry("7C02v3H", "7C02v3H.zip", "2026-01-01")]);
        let older = board(Vendor::Msi, "B450 TOMAHAWK", "7C02", "1.I0");
        assert_eq!(evaluate(&older, &list), Err(Problem::NotListed));
        let max = board(Vendor::Msi, "B450 TOMAHAWK MAX", "7C02", "3.H0");
        assert_eq!(evaluate(&max, &list).unwrap().state, State::Current);
    }

    #[test]
    fn skips_entries_without_checksum() {
        let mut entry = msi_entry("7E51v1A94", "7E51v1A94.zip", "2026-12-02");
        entry["download_sha256"] = json!("");
        assert_eq!(
            evaluate(&tomahawk("1.A90"), &msi_text(vec![entry])),
            Err(Problem::NotListed)
        );
    }

    fn asus_text() -> String {
        let entry = |version: &str, date: &str, release: &str| {
            json!({"Version": version, "ReleaseDate": date, "IsRelease": release,
                "Description": "Fix", "sha256": "B".repeat(64),
                "DownloadUrl": {"Global": format!("/pub/ASUS/mb/BIOS/PRIME-X670-P-ASUS-{version}.ZIP?model=x"), "China": null}})
        };
        json!({"Status": "SUCCESS", "Result": {"Model": "PRIME X670-P", "Obj": [
            {"Name": "Firmware", "Files": [entry("9999", "2026/12/24", "1")]},
            {"Name": "BIOS", "Files": [
                entry("4020", "2026/12/20", "0"),
                entry("4016", "2026/12/10", "1"),
                entry("0805", "2026/09/21", "1")]}
        ]}})
        .to_string()
    }

    #[test]
    fn finds_the_newest_asus_release() {
        let own = board(Vendor::Asus, "PRIME X670-P", "", "0805");
        let found = evaluate(&own, &asus_text()).unwrap();
        assert_eq!(found.state, State::Newer);
        assert_eq!(found.latest.version, "4016");
        assert_eq!(found.latest.date, "2026-12-10");
        assert_eq!(
            found.latest.url,
            "https://dlcdnets.asus.com/pub/ASUS/mb/BIOS/PRIME-X670-P-ASUS-4016.ZIP"
        );
    }

    #[test]
    fn refuses_a_different_asus_model() {
        let other = board(Vendor::Asus, "PRIME X670-P WIFI", "", "0805");
        assert_eq!(evaluate(&other, &asus_text()), Err(Problem::NotListed));
    }

    #[test]
    fn treats_a_web_page_as_refusal() {
        assert_eq!(
            evaluate(&tomahawk("1.A90"), "<html>Access denied</html>"),
            Err(Problem::Refused)
        );
    }

    #[test]
    fn opens_the_right_page() {
        let mut gigabyte = board(Vendor::Gigabyte, "B650 AORUS ELITE AX", "", "F5");
        gigabyte.revision = "1.0".into();
        assert_eq!(
            page(&gigabyte, "AMD"),
            "https://www.gigabyte.com/Motherboard/B650-AORUS-ELITE-AX-rev-10/support"
        );
        gigabyte.revision = "x.x".into();
        assert_eq!(
            page(&gigabyte, "AMD"),
            "https://www.gigabyte.com/Support/Consumer/Download"
        );
        assert_eq!(
            page(&board(Vendor::AsRock, "B650M-HDV/M.2", "", ""), "AMD Ryzen"),
            "https://www.asrock.com/mb/AMD/B650M-HDVM.2/index.asp#BIOS"
        );
        assert_eq!(
            page(&board(Vendor::Asus, "PRIME X670-P", "", ""), ""),
            "https://www.asus.com/supportonly/prime%20x670-p/helpdesk_bios/"
        );
        assert_eq!(
            page(&tomahawk(""), ""),
            "https://www.msi.com/Motherboard/MAG-X870-TOMAHAWK-WIFI/support"
        );
    }
}
