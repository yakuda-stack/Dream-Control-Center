use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use super::web::{self, SendProblem};
use super::{Problem, Release, list, vendor};
use crate::board::Board;
use crate::root::user_config;

const RELAY: &str = "https://dcb-feedback.sroller108.workers.dev";
const APP: (&str, &str) = ("x-dcb-app", "dream-control-center");
const ISSUE: &str = "https://github.com/yakuda-stack/Dream-Control-Center/issues/new";
const SENT: &str = "reported";

pub struct Own<'a> {
    pub archive: &'a Path,
    pub image: &'a Path,
    pub sha256: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    kind: &'static str,
    title: String,
    text: String,
    link: String,
}

impl Report {
    pub fn new(board: &Board, own: Option<&Own>) -> Option<Self> {
        if board.model.is_empty() {
            return None;
        }
        let name = format!("{} {}", board.vendor_name, board.model);
        let entry = list::entry(board, own);
        let field = |name: &str| entry[name].as_str().unwrap_or_default().to_string();
        let block = format!(
            "```json\n{}\n```",
            serde_json::to_string_pretty(&entry).unwrap_or_default()
        );
        let page = vendor::page(board, "");
        let installed = &board.bios_version;
        Some(match own {
            Some(own) => Self {
                kind: "bios_entry",
                title: match field("version") {
                    version if version.is_empty() => {
                        format!("{name} {}", own.sha256.get(..8).unwrap_or_default())
                    }
                    version => format!("{name} {version}"),
                },
                text: format!("New BIOS version. Installed: {installed}\n{page}\n{block}"),
                link: field("url"),
            },
            None => Self {
                kind: "bios_missing",
                title: name,
                text: format!("Not in the BIOS list. Installed: {installed}\n{page}\n{block}"),
                link: String::new(),
            },
        })
    }

    pub fn broken(board: &Board, release: &Release, problem: Problem) -> Option<Self> {
        let reason = match problem {
            Problem::Refused => "The vendor refused the download",
            Problem::NotListed => "The file was not found (404)",
            Problem::Damaged => "The checksum is different or the archive is damaged",
            Problem::WrongBoard => "The file is for a different mainboard",
            Problem::NoImage => "There is no clear BIOS file in the archive",
            Problem::Offline | Problem::Disk => return None,
        };
        let mark = release.sha256.get(..8).unwrap_or_default();
        Some(Self {
            kind: "bios_broken",
            title: format!(
                "{} {} {} ({mark})",
                board.vendor_name, board.model, release.version
            ),
            text: format!(
                "The entry in the BIOS list does not work. {reason}.\nInstalled: {}\nLink: {}\nSHA-256: {}\n{}",
                board.bios_version,
                release.url,
                release.sha256,
                vendor::page(board, "")
            ),
            link: release.url.clone(),
        })
    }

    pub fn issue_page(&self) -> String {
        format!(
            "{ISSUE}?title={}&body={}",
            vendor::encode(&format!("BIOS: {}", self.title)),
            vendor::encode(&self.text)
        )
    }

    pub fn send(&self) -> Result<(), SendProblem> {
        if self.was_sent() {
            return Ok(());
        }
        web::send(RELAY, APP, &self.payload())?;
        self.remember();
        Ok(())
    }

    fn payload(&self) -> Value {
        json!({
            "kind": self.kind,
            "consent": true,
            "title": self.title,
            "text": self.text,
            "link": self.link,
        })
    }

    fn key(&self) -> String {
        format!("{} {}", self.kind, self.title)
    }

    fn was_sent(&self) -> bool {
        user_config(SENT)
            .and_then(|path| fs::read_to_string(path).ok())
            .is_some_and(|text| text.lines().any(|line| line == self.key()))
    }

    fn remember(&self) {
        let Some(path) = user_config(SENT) else {
            return;
        };
        if let Some(folder) = path.parent() {
            let _ = fs::create_dir_all(folder);
        }
        let mut text = fs::read_to_string(&path).unwrap_or_default();
        text.push_str(&self.key());
        text.push('\n');
        if let Err(error) = fs::write(&path, text) {
            eprintln!("{}: {error}", path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bios::image::tests::tomahawk;

    fn msi() -> Board {
        let mut board = tomahawk();
        board.vendor_name = "MSI".into();
        board
    }

    #[test]
    fn describes_a_new_version() {
        let own = Own {
            archive: Path::new("/home/someone/7E51v1A94 (1).zip"),
            image: Path::new("/home/someone/E7E51AMS.1A94"),
            sha256: "abc",
        };
        let report = Report::new(&msi(), Some(&own)).unwrap();
        assert_eq!(report.kind, "bios_entry");
        assert_eq!(report.title, "MSI MAG X870 TOMAHAWK WIFI 1.A94");
        assert_eq!(
            report.link,
            "https://download.msi.com/bos_exe/mb/7E51v1A94.zip"
        );
        assert!(!report.text.contains("someone"));
        let payload = report.payload();
        let keys: Vec<&String> = payload.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["consent", "kind", "link", "text", "title"]);
    }

    #[test]
    fn describes_a_broken_entry() {
        let release = Release {
            version: "1.A94".into(),
            date: String::new(),
            url: "https://download.msi.com/bos_exe/mb/7E51v1A94.zip".into(),
            sha256: "5f945a9a91b2".into(),
            notes: String::new(),
        };
        let report = Report::broken(&msi(), &release, Problem::NotListed).unwrap();
        assert_eq!(report.kind, "bios_broken");
        assert_eq!(report.title, "MSI MAG X870 TOMAHAWK WIFI 1.A94 (5f945a9a)");
        assert!(report.text.contains("404"));
        assert_eq!(report.link, release.url);
        assert_eq!(Report::broken(&msi(), &release, Problem::Offline), None);
        assert_eq!(Report::broken(&msi(), &release, Problem::Disk), None);
    }

    #[test]
    fn describes_a_missing_board() {
        let report = Report::new(&msi(), None).unwrap();
        assert_eq!(report.kind, "bios_missing");
        assert_eq!(report.title, "MSI MAG X870 TOMAHAWK WIFI");
        assert!(report.text.contains("Installed: 1.A90"));
        assert!(report.issue_page().starts_with(ISSUE));
        let mut unknown = msi();
        unknown.model.clear();
        assert_eq!(Report::new(&unknown, None), None);
    }
}
