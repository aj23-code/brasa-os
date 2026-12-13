//! Brasa's polkit authentication agent: when an app needs administrator
//! rights (installing system software, changing a system setting, `pkexec`),
//! polkitd asks the agent of the person's session to check who is there. The
//! agent (binary `brasa-polkit-agent`) starts Brasa's admin prompt
//! (`brasa-admin-prompt`, or `BRASA_ADMIN_PROMPT`) with the request as JSON on
//! stdin; the prompt checks the password through polkit's helper itself and
//! its exit status says how it went (0 allowed, 1 cancelled).

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::Arc;

use tokio::io::AsyncWriteExt;
use tokio::sync::{oneshot, Mutex};
use zbus::{interface, zvariant::OwnedValue};

pub const AUTHORITY: &str = "org.freedesktop.PolicyKit1";
pub const AUTHORITY_PATH: &str = "/org/freedesktop/PolicyKit1/Authority";
pub const AUTHORITY_INTERFACE: &str = "org.freedesktop.PolicyKit1.Authority";
pub const AGENT_PATH: &str = "/org/brasa/PolicyKit1/AuthenticationAgent";

/// polkit's identities (who may approve) as user and group ids.
pub fn identities(list: &[(String, HashMap<String, OwnedValue>)]) -> (Vec<u32>, Vec<u32>) {
    let id = |details: &HashMap<String, OwnedValue>, key: &str| details.get(key).and_then(|v| u32::try_from(v).ok());
    let mut uids = Vec::new();
    let mut gids = Vec::new();
    for (kind, details) in list {
        match kind.as_str() {
            "unix-user" => uids.extend(id(details, "uid")),
            "unix-group" => gids.extend(id(details, "gid")),
            _ => {}
        }
    }
    (uids, gids)
}

/// What the admin prompt reads on stdin (`brasa_login::polkit::Request`).
pub fn request_json(action: &str, message: &str, cookie: &str, uids: &[u32], gids: &[u32]) -> String {
    let ids = |v: &[u32]| v.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
    format!(
        r#"{{"message":{},"action":{},"cookie":{},"uids":[{}],"gids":[{}]}}"#,
        json_string(message),
        json_string(action),
        json_string(cookie),
        ids(uids),
        ids(gids)
    )
}

fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.PolicyKit1.Error")]
pub enum AgentError {
    #[zbus(error)]
    ZBus(zbus::Error),
    Cancelled(String),
    Failed(String),
}

#[derive(Default)]
pub struct Agent {
    /// Requests waiting or showing, by cookie: send to cancel.
    cancels: Arc<Mutex<HashMap<String, oneshot::Sender<()>>>>,
    /// One prompt at a time; the others wait their turn.
    turn: Arc<Mutex<()>>,
}

fn prompt_command() -> Vec<String> {
    std::env::var("BRASA_ADMIN_PROMPT").unwrap_or_else(|_| "brasa-admin-prompt".into()).split_whitespace().map(str::to_string).collect()
}

#[interface(name = "org.freedesktop.PolicyKit1.AuthenticationAgent")]
impl Agent {
    async fn begin_authentication(
        &self,
        action_id: String,
        message: String,
        _icon_name: String,
        _details: HashMap<String, String>,
        cookie: String,
        identities: Vec<(String, HashMap<String, OwnedValue>)>,
    ) -> Result<(), AgentError> {
        let (cancel, mut cancelled) = oneshot::channel();
        self.cancels.lock().await.insert(cookie.clone(), cancel);
        let result = async {
            let _turn = tokio::select! {
                t = self.turn.lock() => t,
                _ = &mut cancelled => return Err(AgentError::Cancelled("cancelled".into())),
            };
            let (uids, gids) = self::identities(&identities);
            let cmd = prompt_command();
            let (program, args) = cmd.split_first().ok_or_else(|| AgentError::Failed("no admin prompt".into()))?;
            let mut child = tokio::process::Command::new(program)
                .args(args)
                .stdin(Stdio::piped())
                .kill_on_drop(true)
                .spawn()
                .map_err(|e| AgentError::Failed(format!("can't start {program}: {e}")))?;
            if let Some(mut stdin) = child.stdin.take() {
                let request = request_json(&action_id, &message, &cookie, &uids, &gids);
                stdin.write_all(request.as_bytes()).await.map_err(|e| AgentError::Failed(e.to_string()))?;
            }
            tokio::select! {
                status = child.wait() => match status.map(|s| s.code()) {
                    Ok(Some(0)) => Ok(()),
                    Ok(Some(1)) => Err(AgentError::Cancelled("cancelled".into())),
                    Ok(code) => Err(AgentError::Failed(format!("the admin prompt failed ({code:?})"))),
                    Err(e) => Err(AgentError::Failed(e.to_string())),
                },
                _ = &mut cancelled => {
                    let _ = child.kill().await;
                    Err(AgentError::Cancelled("cancelled".into()))
                }
            }
        }
        .await;
        self.cancels.lock().await.remove(&cookie);
        result
    }

    async fn cancel_authentication(&self, cookie: String) {
        if let Some(cancel) = self.cancels.lock().await.remove(&cookie) {
            let _ = cancel.send(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::Value;

    #[test]
    fn reads_identities() {
        let v = |n: u32| OwnedValue::try_from(Value::from(n)).unwrap();
        let list = vec![
            ("unix-user".to_string(), HashMap::from([("uid".to_string(), v(1000))])),
            ("unix-group".to_string(), HashMap::from([("gid".to_string(), v(1))])),
            ("unix-netgroup".to_string(), HashMap::new()),
        ];
        assert_eq!(identities(&list), (vec![1000], vec![1]));
    }

    #[test]
    fn request_is_json() {
        let json = request_json("org.freedesktop.policykit.exec", "Run \"id\"\nas root", "c-1", &[1000, 0], &[]);
        assert_eq!(json, r#"{"message":"Run \"id\"\nas root","action":"org.freedesktop.policykit.exec","cookie":"c-1","uids":[1000,0],"gids":[]}"#);
    }
}
