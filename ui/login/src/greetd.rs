//! Logging in through greetd: its IPC is a Unix socket (`GREETD_SOCK`) carrying
//! JSON messages, each after its length as a native-endian u32.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;

use serde::{Deserialize, Serialize};

#[derive(Serialize, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Request<'a> {
    CreateSession { username: &'a str },
    PostAuthMessageResponse { response: Option<&'a str> },
    StartSession { cmd: Vec<String>, env: Vec<String> },
    CancelSession,
}

#[derive(Deserialize, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Response {
    Success,
    Error { error_type: String, description: String },
    AuthMessage { auth_message_type: String, auth_message: String },
}

fn send(stream: &mut UnixStream, request: &Request<'_>) -> std::io::Result<Response> {
    let body = serde_json::to_vec(request)?;
    stream.write_all(&(body.len() as u32).to_ne_bytes())?;
    stream.write_all(&body)?;
    let mut len = [0u8; 4];
    stream.read_exact(&mut len)?;
    let mut reply = vec![0u8; u32::from_ne_bytes(len) as usize];
    stream.read_exact(&mut reply)?;
    serde_json::from_slice(&reply).map_err(std::io::Error::other)
}

#[derive(Debug, PartialEq, Eq)]
pub enum LoginError {
    WrongPassword,
    Other(String),
}

/// Log `user` in with `password` and start `cmd` as their session. On success
/// greetd ends this greeter and starts the session. Blocks; call it off the
/// UI thread.
pub fn log_in(user: &str, password: &str, cmd: Vec<String>) -> Result<(), LoginError> {
    let path = std::env::var("GREETD_SOCK").map_err(|_| LoginError::Other("not running under greetd".into()))?;
    let mut stream = UnixStream::connect(path).map_err(|e| LoginError::Other(e.to_string()))?;
    let io = |e: std::io::Error| LoginError::Other(e.to_string());
    let mut reply = send(&mut stream, &Request::CreateSession { username: user }).map_err(io)?;
    loop {
        match reply {
            Response::AuthMessage { auth_message_type, .. } => {
                let answer = matches!(auth_message_type.as_str(), "secret" | "visible").then_some(password);
                reply = send(&mut stream, &Request::PostAuthMessageResponse { response: answer }).map_err(io)?;
            }
            Response::Success => break,
            Response::Error { error_type, description } => {
                let _ = send(&mut stream, &Request::CancelSession);
                return Err(if error_type == "auth_error" { LoginError::WrongPassword } else { LoginError::Other(description) });
            }
        }
    }
    match send(&mut stream, &Request::StartSession { cmd, env: Vec::new() }).map_err(io)? {
        Response::Success => Ok(()),
        Response::Error { description, .. } => Err(LoginError::Other(description)),
        Response::AuthMessage { .. } => Err(LoginError::Other("greetd asked again".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_match_greetd() {
        let json = serde_json::to_string(&Request::CreateSession { username: "ana" }).unwrap();
        assert_eq!(json, r#"{"type":"create_session","username":"ana"}"#);
        let json = serde_json::to_string(&Request::PostAuthMessageResponse { response: Some("pw") }).unwrap();
        assert_eq!(json, r#"{"type":"post_auth_message_response","response":"pw"}"#);
        let r: Response = serde_json::from_str(r#"{"type":"auth_message","auth_message_type":"secret","auth_message":"Password: "}"#).unwrap();
        assert_eq!(r, Response::AuthMessage { auth_message_type: "secret".into(), auth_message: "Password: ".into() });
        let r: Response = serde_json::from_str(r#"{"type":"error","error_type":"auth_error","description":"pam"}"#).unwrap();
        assert!(matches!(r, Response::Error { .. }));
    }
}
