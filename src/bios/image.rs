use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use super::Problem;
use super::vendor::line_of;
use crate::board::{Board, Vendor};

const SMALLEST: u64 = 4 * 1024 * 1024;
const LARGEST: u64 = 256 * 1024 * 1024;
const NO_IMAGE: [&str; 12] = [
    "exe", "efi", "txt", "pdf", "bat", "nsh", "zip", "sys", "dll", "msi", "html", "part",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    Yes,
    Unknown,
    No,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub path: PathBuf,
    pub fit: Fit,
}

pub fn prepare(source: &Path, folder: &Path, board: &Board) -> Result<Image, Problem> {
    let name = name_of(source);
    let is_zip = source
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("zip"));
    if is_zip {
        return unpack(source, folder, board);
    }
    let size = fs::metadata(source).map_err(|_| Problem::Disk)?.len();
    if !could_be_image(&name, size) {
        return Err(Problem::NoImage);
    }
    match fit(board, &name) {
        Fit::No => Err(Problem::WrongBoard),
        fit => Ok(Image {
            path: source.to_path_buf(),
            fit,
        }),
    }
}

fn unpack(source: &Path, folder: &Path, board: &Board) -> Result<Image, Problem> {
    let file = File::open(source).map_err(|_| Problem::Disk)?;
    let mut archive = zip::ZipArchive::new(file).map_err(|_| Problem::Damaged)?;
    let mut candidates = Vec::new();
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(|_| Problem::Damaged)?;
        let Some(path) = entry.enclosed_name() else {
            continue;
        };
        let name = name_of(&path);
        if entry.is_file() && could_be_image(&name, entry.size()) {
            candidates.push((index, fit(board, &name), name));
        }
    }
    if candidates.is_empty() {
        return Err(Problem::NoImage);
    }
    candidates.retain(|(_, fit, _)| *fit != Fit::No);
    if candidates.iter().any(|(_, fit, _)| *fit == Fit::Yes) {
        candidates.retain(|(_, fit, _)| *fit == Fit::Yes);
    }
    let [(index, fit, name)] = candidates.as_slice() else {
        return Err(if candidates.is_empty() {
            Problem::WrongBoard
        } else {
            Problem::NoImage
        });
    };
    fs::create_dir_all(folder).map_err(|_| Problem::Disk)?;
    let path = folder.join(name);
    let entry = archive.by_index(*index).map_err(|_| Problem::Damaged)?;
    let size = entry.size();
    let mut target = File::create(&path).map_err(|_| Problem::Disk)?;
    let written = io::copy(&mut entry.take(LARGEST), &mut target).map_err(|_| Problem::Damaged)?;
    if written != size {
        return Err(Problem::Damaged);
    }
    Ok(Image { path, fit: *fit })
}

fn could_be_image(name: &str, size: u64) -> bool {
    let extension = Path::new(name)
        .extension()
        .map(|extension| extension.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    (SMALLEST..=LARGEST).contains(&size)
        && !name.starts_with('.')
        && !NO_IMAGE.contains(&extension.as_str())
}

fn fit(board: &Board, name: &str) -> Fit {
    let name = name.to_uppercase();
    match board.vendor {
        Vendor::Msi => msi_fit(board, &name),
        _ => match rest_after(&board.model, &name) {
            Some(rest) if rest.is_empty() || rest.starts_with(['.', '_']) => {
                if board.vendor == Vendor::Gigabyte {
                    Fit::Unknown
                } else {
                    Fit::Yes
                }
            }
            Some(rest) if board.vendor == Vendor::Asus => {
                if rest.trim_start_matches('-').starts_with("ASUS") {
                    Fit::Yes
                } else {
                    Fit::No
                }
            }
            _ => Fit::Unknown,
        },
    }
}

fn msi_fit(board: &Board, name: &str) -> Fit {
    let code = name.strip_prefix('E').and_then(|rest| rest.get(..4));
    let Some(code) = code.filter(|code| {
        code.starts_with(|c: char| c.is_ascii_digit())
            && code.chars().all(|c| c.is_ascii_alphanumeric())
    }) else {
        return Fit::Unknown;
    };
    if board.code.is_empty() {
        return Fit::Unknown;
    }
    let line = name.rsplit_once('.').and_then(|(_, tail)| line_of(tail));
    let installed = line_of(&board.bios_version);
    if code != board.code || (installed.is_some() && line != installed) {
        Fit::No
    } else {
        Fit::Yes
    }
}

pub fn names_board(board: &Board, name: &str) -> bool {
    fit(board, name) == Fit::Yes || rest_after(&board.model, &name.to_uppercase()).is_some()
}

fn rest_after<'a>(model: &str, name: &'a str) -> Option<&'a str> {
    let mut wanted = model
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .peekable();
    wanted.peek()?;
    for (position, letter) in name.char_indices() {
        if !letter.is_ascii_alphanumeric() {
            if wanted.peek().is_none() {
                return Some(&name[position..]);
            }
            continue;
        }
        match wanted.next() {
            None => return Some(&name[position..]),
            Some(expected) if expected != letter => return None,
            Some(_) => {}
        }
    }
    wanted.peek().is_none().then_some("")
}

fn name_of(path: &Path) -> String {
    crate::root::file_name(path)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::bios::vendor::tests::board;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    pub fn tomahawk() -> Board {
        board(Vendor::Msi, "MAG X870 TOMAHAWK WIFI", "7E51", "1.A90")
    }

    pub fn archive(folder: &Path, files: &[(&str, &[u8])]) -> PathBuf {
        let path = folder.join("bios.zip");
        let mut writer = zip::ZipWriter::new(File::create(&path).unwrap());
        for (name, content) in files {
            writer
                .start_file(*name, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(content).unwrap();
        }
        writer.finish().unwrap();
        path
    }

    #[test]
    fn checks_msi_files() {
        assert_eq!(fit(&tomahawk(), "E7E51AMS.1A94"), Fit::Yes);
        assert_eq!(fit(&tomahawk(), "E7D75AMS.1R3"), Fit::No);
        assert_eq!(fit(&tomahawk(), "MSI.ROM"), Fit::Unknown);
        let older = board(Vendor::Msi, "B450 TOMAHAWK", "7C02", "1.I0");
        assert_eq!(fit(&older, "E7C02AMS.3H0"), Fit::No);
    }

    #[test]
    fn checks_other_vendors() {
        let asus = board(Vendor::Asus, "PRIME X670-P", "", "");
        assert_eq!(fit(&asus, "PRIME-X670-P-ASUS-4016.CAP"), Fit::Yes);
        assert_eq!(fit(&asus, "PRIME-X670-P-WIFI-ASUS-4016.CAP"), Fit::No);
        assert_eq!(fit(&asus, "TUF.CAP"), Fit::Unknown);
        let asrock = board(Vendor::AsRock, "B650M-HDV/M.2", "", "");
        assert_eq!(fit(&asrock, "B650M-HDVM.2_3.20.ROM"), Fit::Yes);
        let shorter = board(Vendor::AsRock, "B650M-HDV", "", "");
        assert_eq!(fit(&shorter, "B650M-HDVM.2_3.20.ROM"), Fit::Unknown);
        let gigabyte = board(Vendor::Gigabyte, "B650 AORUS ELITE AX", "", "");
        assert_eq!(fit(&gigabyte, "B650AORUSELITEAX.F33"), Fit::Unknown);
    }

    #[test]
    fn unpacks_only_the_image() {
        let folder = tempfile::tempdir().unwrap();
        let source = archive(
            folder.path(),
            &[
                ("7E51v1A94/readme.txt", b"text"),
                ("7E51v1A94/E7E51AMS.1A94", &[7; SMALLEST as usize]),
            ],
        );
        let target = folder.path().join("out");
        let image = prepare(&source, &target, &tomahawk()).unwrap();
        assert_eq!(image.fit, Fit::Yes);
        assert_eq!(image.path, target.join("E7E51AMS.1A94"));
        assert_eq!(fs::metadata(&image.path).unwrap().len(), SMALLEST);
        assert_eq!(fs::read_dir(&target).unwrap().count(), 1);
    }

    #[test]
    fn refuses_a_foreign_or_empty_archive() {
        let folder = tempfile::tempdir().unwrap();
        let foreign = archive(folder.path(), &[("E7D75AMS.1R3", &[7; SMALLEST as usize])]);
        assert_eq!(
            prepare(&foreign, folder.path(), &tomahawk()),
            Err(Problem::WrongBoard)
        );
        let empty = archive(folder.path(), &[("readme.txt", b"text")]);
        assert_eq!(
            prepare(&empty, folder.path(), &tomahawk()),
            Err(Problem::NoImage)
        );
        fs::write(folder.path().join("bios.zip"), "no archive").unwrap();
        assert_eq!(
            prepare(&empty, folder.path(), &tomahawk()),
            Err(Problem::Damaged)
        );
    }
}
