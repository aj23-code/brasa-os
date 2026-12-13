//! Checking a password for polkit (an app asking for administrator rights).
//!
//! polkitd hands Brasa's agent (`brasa-polkit-agent`) a cookie; the admin
//! prompt (`brasa-admin-prompt`) asks for the password and gives it, with the
//! cookie, to polkit's own helper, which checks it with PAM and tells polkitd.
//! The helper listens on a socket (`/run/polkit/agent-helper.socket`, polkit
//! 126 and later) and talks in lines: it sends PAM's prompts and messages,
//! escaped like C strings, and ends with SUCCESS or FAILURE.
//!
//! The request the agent sends the prompt is one JSON object on stdin.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;

use serde::{Deserialize, Serialize};

pub const HELPER_SOCKET: &str = "/run/polkit/agent-helper.socket";

/// What the agent asks the prompt to do.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// Why, in the app's words ("Authentication is required to …").
    pub message: String,
    /// polkit's action, e.g. "org.freedesktop.policykit.exec".
    pub action: String,
    /// The secret polkitd gave for this request.
    pub cookie: String,
    /// The people who may approve it, by user id…
    pub uids: Vec<u32>,
    /// …and by group id (each member may).
    pub gids: Vec<u32>,
}

/// How a password check went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Allowed,
    WrongPassword,
}

/// Check `password` for `user` against the request's cookie, through
/// polkit's helper.
pub fn authenticate(user: &str, cookie: &str, password: &str) -> Result<Outcome, String> {
    let stream = UnixStream::connect(HELPER_SOCKET).map_err(|e| format!("can't reach polkit's helper: {e}"))?;
    let reader = stream.try_clone().map_err(|e| e.to_string())?;
    converse(reader, stream, user, cookie, password)
}

/// The helper's side of the talk: who and which request, then answer its
/// prompts with the password until it says how it went.
fn converse(reader: impl Read, mut writer: impl Write, user: &str, cookie: &str, password: &str) -> Result<Outcome, String> {
    writer.write_all(format!("{user}\n{cookie}\n").as_bytes()).map_err(|e| e.to_string())?;
    writer.flush().map_err(|e| e.to_string())?;
    let mut answered = false;
    let mut said = Vec::new();
    for line in BufReader::new(reader).lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.starts_with("PAM_PROMPT_ECHO_OFF") || line.starts_with("PAM_PROMPT_ECHO_ON") {
            if answered {
                // A second question (a code from another device): only a
                // password can be given here.
                writer.write_all(b"\n").map_err(|e| e.to_string())?;
                writer.flush().map_err(|e| e.to_string())?;
                continue;
            }
            answered = true;
            writer.write_all(format!("{password}\n").as_bytes()).map_err(|e| e.to_string())?;
            writer.flush().map_err(|e| e.to_string())?;
        } else if let Some(msg) = line.strip_prefix("PAM_ERROR_MSG ").or_else(|| line.strip_prefix("PAM_TEXT_INFO ")) {
            said.push(unescape(msg));
        } else if line.starts_with("SUCCESS") {
            return Ok(Outcome::Allowed);
        } else if line.starts_with("FAILURE") {
            return Ok(Outcome::WrongPassword);
        }
    }
    Err(if said.is_empty() { "polkit's helper stopped answering".into() } else { said.join(" ") })
}

/// Undo C-style escaping (`\n`, `\"`, `\\`, `\303`…) as the helper sends it.
pub fn unescape(s: &str) -> String {
    let mut bytes = Vec::with_capacity(s.len());
    let mut chars = s.bytes().peekable();
    while let Some(b) = chars.next() {
        if b != b'\\' {
            bytes.push(b);
            continue;
        }
        match chars.next() {
            Some(b'n') => bytes.push(b'\n'),
            Some(b't') => bytes.push(b'\t'),
            Some(b'r') => bytes.push(b'\r'),
            Some(b'b') => bytes.push(8),
            Some(b'f') => bytes.push(12),
            Some(d @ b'0'..=b'7') => {
                let mut n = (d - b'0') as u32;
                for _ in 0..2 {
                    match chars.peek() {
                        Some(&d @ b'0'..=b'7') => {
                            n = n * 8 + (d - b'0') as u32;
                            chars.next();
                        }
                        _ => break,
                    }
                }
                bytes.push(n as u8);
            }
            Some(other) => bytes.push(other),
            None => bytes.push(b'\\'),
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn talk(helper_says: &str) -> (Result<Outcome, String>, String) {
        let mut sent = Vec::new();
        let result = converse(helper_says.as_bytes(), &mut sent, "ana", "cookie-1", "hunter2");
        (result, String::from_utf8(sent).unwrap())
    }

    #[test]
    fn answers_the_password_prompt() {
        let (result, sent) = talk("PAM_PROMPT_ECHO_OFF Password: \nSUCCESS\n");
        assert_eq!(result, Ok(Outcome::Allowed));
        assert_eq!(sent, "ana\ncookie-1\nhunter2\n");
    }

    #[test]
    fn wrong_password() {
        let (result, _) = talk("PAM_PROMPT_ECHO_OFF Password: \nPAM_ERROR_MSG Authentication failure\nFAILURE\n");
        assert_eq!(result, Ok(Outcome::WrongPassword));
    }

    #[test]
    fn helper_going_away_is_an_error() {
        let (result, _) = talk("PAM_ERROR_MSG No such user \\\"ana\\\"\n");
        assert_eq!(result, Err("No such user \"ana\"".into()));
    }

    #[test]
    fn gives_the_password_once() {
        let (_, sent) = talk("PAM_PROMPT_ECHO_OFF Password: \nPAM_PROMPT_ECHO_ON Code: \nFAILURE\n");
        assert_eq!(sent, "ana\ncookie-1\nhunter2\n\n");
    }

    #[test]
    fn unescapes_like_c() {
        assert_eq!(unescape(r#"a\nb\\c\"d"#), "a\nb\\c\"d");
        assert_eq!(unescape(r"caf\303\251"), "café");
    }

    #[test]
    fn request_round_trips() {
        let r = Request { message: "Run id as root".into(), action: "org.freedesktop.policykit.exec".into(), cookie: "c".into(), uids: vec![1000], gids: vec![1] };
        let json = serde_json::to_string(&r).unwrap();
        assert_eq!(serde_json::from_str::<Request>(&json).unwrap(), r);
    }
}
