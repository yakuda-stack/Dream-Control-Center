use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;
use sha2::{Digest, Sha256};
use ureq::http::Uri;

use super::Problem;

const USER_AGENT: &str = concat!(
    "DreamControlCenter/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/yakuda-stack/Dream-Control-Center)"
);
const TEXT_LIMIT: u64 = 8 * 1024 * 1024;
const FILE_LIMIT: u64 = 256 * 1024 * 1024;

pub fn text(url: &str, domain: &str) -> Result<String, Problem> {
    let mut text = String::new();
    let (reader, _) = open(url, domain)?;
    reader
        .take(TEXT_LIMIT)
        .read_to_string(&mut text)
        .map_err(|_| Problem::Offline)?;
    Ok(text)
}

pub fn download(
    url: &str,
    domain: &str,
    sha256: &str,
    target: &Path,
    mut progress: impl FnMut(f32),
) -> Result<(), Problem> {
    if hash_of(target).is_some_and(|hash| hash.eq_ignore_ascii_case(sha256)) {
        return Ok(());
    }
    let (mut reader, length) = open(url, domain)?;
    let part = target.with_extension("part");
    let mut file = File::create(&part).map_err(|_| Problem::Disk)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    let mut received: u64 = 0;
    loop {
        let count = reader.read(&mut buffer).map_err(|_| Problem::Offline)?;
        if count == 0 {
            break;
        }
        received += count as u64;
        if received > FILE_LIMIT {
            return Err(Problem::Damaged);
        }
        hash.update(&buffer[..count]);
        file.write_all(&buffer[..count])
            .map_err(|_| Problem::Disk)?;
        if let Some(length) = length.filter(|length| *length > 0) {
            progress((received as f32 / length as f32).min(1.0));
        }
    }
    file.sync_all().map_err(|_| Problem::Disk)?;
    if !hex(&hash.finalize()).eq_ignore_ascii_case(sha256) {
        let _ = fs::remove_file(&part);
        return Err(Problem::Damaged);
    }
    fs::rename(&part, target).map_err(|_| Problem::Disk)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendProblem {
    Offline,
    TooMany,
    Refused,
}

pub fn send(url: &str, header: (&str, &str), content: &Value) -> Result<(), SendProblem> {
    if let Some(folder) = std::env::var_os("DCC_WEB") {
        let path = PathBuf::from(folder).join("sent.json");
        return fs::write(path, content.to_string()).map_err(|_| SendProblem::Offline);
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .user_agent(USER_AGENT)
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .into();
    agent
        .post(url)
        .header(header.0, header.1)
        .header("content-type", "application/json")
        .send(content.to_string())
        .map(|_| ())
        .map_err(|error| match error {
            ureq::Error::StatusCode(429) => SendProblem::TooMany,
            ureq::Error::StatusCode(_) => SendProblem::Refused,
            _ => SendProblem::Offline,
        })
}

pub fn belongs_to(host: &str, domain: &str) -> bool {
    host == domain
        || host
            .strip_suffix(domain)
            .is_some_and(|rest| rest.ends_with('.'))
}

fn open(url: &str, domain: &str) -> Result<(Box<dyn Read>, Option<u64>), Problem> {
    let uri: Uri = url.parse().map_err(|_| Problem::NotListed)?;
    let host = uri.host().unwrap_or_default();
    if uri.scheme_str() != Some("https") || !belongs_to(host, domain) {
        return Err(Problem::NotListed);
    }
    if let Some(folder) = std::env::var_os("DCC_WEB") {
        let path = PathBuf::from(folder).join(format!("{host}{}", uri.path()));
        let file = File::open(path).map_err(|_| Problem::Offline)?;
        let length = file.metadata().ok().map(|data| data.len());
        return Ok((Box::new(file), length));
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .user_agent(USER_AGENT)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(Duration::from_secs(600)))
        .build()
        .into();
    let response = agent.get(url).call().map_err(|error| match error {
        ureq::Error::StatusCode(404) => Problem::NotListed,
        ureq::Error::StatusCode(_) => Problem::Refused,
        _ => Problem::Offline,
    })?;
    let final_host = ureq::ResponseExt::get_uri(&response)
        .host()
        .unwrap_or_default();
    if !belongs_to(final_host, domain) {
        return Err(Problem::Refused);
    }
    let body = response.into_body();
    let length = body.content_length();
    Ok((Box::new(body.into_reader()), length))
}

pub fn hash_of(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let count = file.read(&mut buffer).ok()?;
        if count == 0 {
            return Some(hex(&hash.finalize()));
        }
        hash.update(&buffer[..count]);
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_the_vendor_domain() {
        assert!(belongs_to("download-2.msi.com", "msi.com"));
        assert!(belongs_to("msi.com", "msi.com"));
        assert!(!belongs_to("evilmsi.com", "msi.com"));
        assert!(!belongs_to("msi.com.example.org", "msi.com"));
    }

    #[test]
    fn refuses_foreign_and_plain_addresses() {
        assert_eq!(
            text("https://example.org/a", "msi.com"),
            Err(Problem::NotListed)
        );
        assert_eq!(
            text("http://www.msi.com/a", "msi.com"),
            Err(Problem::NotListed)
        );
    }

    #[test]
    fn hashes_files() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a");
        fs::write(&file, "abc").unwrap();
        assert_eq!(
            hash_of(&file).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
