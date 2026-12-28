use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};

use crate::fand::service;

const SCRIPT: &str = include_str!("setup.sh");
const PKEXEC_DISMISSED: i32 = 126;
const LOG_LINES: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Search,
    Install,
    Boost,
    Test,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Search,
    Packages,
    Build,
    Install,
    Load,
    Test,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Cancelled,
    Works,
    Silent,
    Useless,
    NoFans,
    Ready,
    ReadOnly,
    Nothing,
    Reboot,
    Headers,
    Unloaded,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub outcome: Outcome,
    pub slow: i32,
    pub fast: i32,
    pub log: String,
}

pub fn run(action: Action, mut on_step: impl FnMut(Step)) -> Report {
    let mut parser = Parser::default();
    let word = match action {
        Action::Search => "search",
        Action::Install => "install",
        Action::Boost => "boost",
        Action::Test => "test",
    };
    let variable =
        |name: &str, default: &str| std::env::var(name).unwrap_or_else(|_| default.to_string());
    let child = Command::new("pkexec")
        .args(["sh", "-c", SCRIPT, "dream-control-center", word])
        .arg(variable("DCC_ROOT", ""))
        .arg(variable("DCC_ETC", "/etc"))
        .arg(service::UNIT)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn();
    let Ok(mut child) = child else {
        return parser.report(None);
    };
    if let Some(output) = child.stdout.take() {
        for line in BufReader::new(output).split(b'\n').map_while(Result::ok) {
            if let Some(step) = parser.line(&String::from_utf8_lossy(&line)) {
                on_step(step);
            }
        }
    }
    parser.report(child.wait().ok().and_then(|status| status.code()))
}

#[derive(Default)]
struct Parser {
    result: Option<Outcome>,
    fan: (i32, i32),
    log: Vec<String>,
}

impl Parser {
    fn line(&mut self, line: &str) -> Option<Step> {
        if let Some(word) = line.strip_prefix("@step ") {
            return step(word.trim());
        }
        if let Some(word) = line.strip_prefix("@result ") {
            self.result = Some(outcome(word.trim()));
        } else if let Some(values) = line.strip_prefix("@fan ") {
            let mut values = values
                .split_whitespace()
                .map(|value| value.parse().unwrap_or(0));
            let fan = (values.next().unwrap_or(0), values.next().unwrap_or(0));
            if fan.1 - fan.0 >= self.fan.1 - self.fan.0 {
                self.fan = fan;
            }
        } else if !line.trim().is_empty() {
            self.log.push(line.trim_end().to_string());
        }
        None
    }

    fn report(self, code: Option<i32>) -> Report {
        let outcome = match (self.result, code) {
            (Some(outcome), _) => outcome,
            (None, Some(PKEXEC_DISMISSED)) => Outcome::Cancelled,
            _ => Outcome::Failed,
        };
        let start = self.log.len().saturating_sub(LOG_LINES);
        Report {
            outcome,
            slow: self.fan.0,
            fast: self.fan.1,
            log: self.log[start..].join("\n"),
        }
    }
}

fn step(word: &str) -> Option<Step> {
    match word {
        "search" => Some(Step::Search),
        "packages" => Some(Step::Packages),
        "build" => Some(Step::Build),
        "install" => Some(Step::Install),
        "load" => Some(Step::Load),
        "test" => Some(Step::Test),
        _ => None,
    }
}

fn outcome(word: &str) -> Outcome {
    match word {
        "works" => Outcome::Works,
        "silent" => Outcome::Silent,
        "useless" => Outcome::Useless,
        "nofans" => Outcome::NoFans,
        "ready" => Outcome::Ready,
        "readonly" => Outcome::ReadOnly,
        "nothing" => Outcome::Nothing,
        "reboot" => Outcome::Reboot,
        "headers" => Outcome::Headers,
        "unloaded" => Outcome::Unloaded,
        _ => Outcome::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str, code: i32) -> Report {
        let mut parser = Parser::default();
        for line in text.lines() {
            parser.line(line);
        }
        parser.report(Some(code))
    }

    #[test]
    fn reads_result_and_best_fan() {
        let report = parse(
            "@step test\nhello\n@fan 700 710\n@fan 800 1600\n@result works\n",
            0,
        );
        assert_eq!(report.outcome, Outcome::Works);
        assert_eq!((report.slow, report.fast), (800, 1600));
        assert_eq!(report.log, "hello");
    }

    #[test]
    fn missing_result_is_a_failure_or_cancel() {
        assert_eq!(parse("", 126).outcome, Outcome::Cancelled);
        assert_eq!(parse("error", 1).outcome, Outcome::Failed);
    }
}
