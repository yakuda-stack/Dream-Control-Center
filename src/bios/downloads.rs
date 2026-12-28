use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::Problem;
use super::image::{self, Image};
use crate::board::Board;
use crate::root::{file_name, sorted_entries};

const SMALLEST: u64 = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Candidate {
    path: PathBuf,
    size: u64,
    changed: i64,
}

pub struct Watch {
    folder: PathBuf,
    since: i64,
    growing: Vec<Candidate>,
    checked: Vec<Candidate>,
}

impl Watch {
    pub fn start() -> Option<Self> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
        Some(Self::new(folder()?, i64::try_from(now).ok()?))
    }

    fn new(folder: PathBuf, since: i64) -> Self {
        Self {
            folder,
            since,
            growing: Vec::new(),
            checked: Vec::new(),
        }
    }

    pub fn look(
        &mut self,
        board: &Board,
        target: &Path,
    ) -> Option<(PathBuf, Result<Image, Problem>)> {
        let present: Vec<Candidate> = sorted_entries(&self.folder)
            .into_iter()
            .filter_map(|path| self.candidate(path))
            .collect();
        let finished: Vec<Candidate> = present
            .iter()
            .filter(|file| self.growing.contains(file) && !self.checked.contains(file))
            .cloned()
            .collect();
        self.growing = present;
        for file in finished {
            let result = image::prepare(&file.path, target, board);
            let path = file.path.clone();
            self.checked.push(file);
            match result {
                Ok(image) if image::names_board(board, &file_name(&image.path)) => {
                    return Some((path, Ok(image)));
                }
                Err(Problem::WrongBoard) => return Some((path, Err(Problem::WrongBoard))),
                _ => {}
            }
        }
        None
    }

    fn candidate(&self, path: PathBuf) -> Option<Candidate> {
        let data = fs::metadata(&path).ok()?;
        let fresh = data.is_file() && data.len() >= SMALLEST && data.ctime() >= self.since;
        fresh.then(|| Candidate {
            path,
            size: data.len(),
            changed: data.ctime(),
        })
    }
}

fn folder() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let config =
        std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from);
    let named = fs::read_to_string(config.join("user-dirs.dirs"))
        .ok()
        .and_then(|text| named_folder(&text, &home));
    Some(named.unwrap_or_else(|| home.join("Downloads")))
}

fn named_folder(text: &str, home: &Path) -> Option<PathBuf> {
    let value = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("XDG_DOWNLOAD_DIR="))?
        .trim_matches('"');
    match value.strip_prefix("$HOME") {
        Some(rest) => Some(home.join(rest.trim_start_matches('/'))),
        None => value.starts_with('/').then(|| PathBuf::from(value)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bios::image::tests::{archive, tomahawk};

    const IMAGE: usize = 4 * 1024 * 1024;

    fn random(seed: u32) -> Vec<u8> {
        let mut state = seed;
        (0..IMAGE)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (state >> 24) as u8
            })
            .collect()
    }

    #[test]
    fn finds_a_finished_download_once() {
        let folder = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        let mut watch = Watch::new(folder.path().into(), 0);
        archive(folder.path(), &[("a/E7E51AMS.1A94", &random(1))]);
        assert!(watch.look(&tomahawk(), target.path()).is_none());
        let (_, result) = watch.look(&tomahawk(), target.path()).unwrap();
        assert_eq!(file_name(&result.unwrap().path), "E7E51AMS.1A94");
        assert!(watch.look(&tomahawk(), target.path()).is_none());
    }

    #[test]
    fn ignores_other_and_old_files() {
        let folder = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        archive(folder.path(), &[("holiday.raw", &random(2))]);
        let mut watch = Watch::new(folder.path().into(), 0);
        watch.look(&tomahawk(), target.path());
        assert!(watch.look(&tomahawk(), target.path()).is_none());
        archive(folder.path(), &[("E7E51AMS.1A94", &random(3))]);
        let mut later = Watch::new(folder.path().into(), i64::MAX);
        later.look(&tomahawk(), target.path());
        assert!(later.look(&tomahawk(), target.path()).is_none());
    }

    #[test]
    fn reports_a_file_for_another_board() {
        let folder = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        archive(folder.path(), &[("E7D75AMS.1R3", &random(4))]);
        let mut watch = Watch::new(folder.path().into(), 0);
        watch.look(&tomahawk(), target.path());
        let (_, result) = watch.look(&tomahawk(), target.path()).unwrap();
        assert_eq!(result, Err(Problem::WrongBoard));
    }

    #[test]
    fn reads_the_download_folder() {
        let home = Path::new("/home/a");
        assert_eq!(
            named_folder("XDG_DOWNLOAD_DIR=\"$HOME/Geladen\"\n", home),
            Some("/home/a/Geladen".into())
        );
        assert_eq!(
            named_folder("XDG_DOWNLOAD_DIR=\"/data/dl\"", home),
            Some("/data/dl".into())
        );
        assert_eq!(named_folder("XDG_MUSIC_DIR=\"/x\"", home), None);
    }
}
