//! brasa-keyring-agent: asks for the keyring's password when oo7 needs it
//! (a keyring that didn't open at login, or an app making a new keyring).
//!
//! oo7's daemon hands its password prompts to whoever owns
//! `org.kde.secretprompter` on the session bus (the protocol Plasma's prompt
//! uses; the Brasa session points oo7 at it). For each request this starts
//! Brasa's keyring prompt (`brasa-keyring-prompt`, or `BRASA_KEYRING_PROMPT`)
//! and returns at once; the prompt answers oo7 itself, on the request object
//! oo7 named (`org.kde.secretprompter.request`: Accepted with the password
//! over a file descriptor, Rejected, Dismissed).

use zbus::message::Header;
use zbus::zvariant::OwnedObjectPath;

const NAME: &str = "org.kde.secretprompter";
const PATH: &str = "/SecretPrompter";

struct Prompter;

impl Prompter {
    fn start(role: &str, header: &Header<'_>, request: &OwnedObjectPath, keyring: &str) -> zbus::fdo::Result<()> {
        let sender = header.sender().ok_or_else(|| zbus::fdo::Error::Failed("no sender".into()))?;
        let program = std::env::var("BRASA_KEYRING_PROMPT").unwrap_or_else(|_| "brasa-keyring-prompt".into());
        let mut child = std::process::Command::new(&program)
            .args(["--role", role, "--service", sender.as_str(), "--request", request.as_str(), "--keyring", keyring])
            .spawn()
            .map_err(|e| zbus::fdo::Error::Failed(format!("can't start {program}: {e}")))?;
        // Reap it when it closes. (Not by ignoring SIGCHLD: the prompt would
        // inherit that, and its own child processes, PAM's password check and
        // systemctl, could no longer be waited for.)
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
}

#[zbus::interface(name = "org.kde.secretprompter")]
impl Prompter {
    async fn unlock_collection_prompt(&self, request: OwnedObjectPath, _window_id: &str, _activation_token: &str, collection_name: &str, #[zbus(header)] header: Header<'_>) -> zbus::fdo::Result<()> {
        Self::start("unlock", &header, &request, collection_name)
    }

    async fn create_collection_prompt(&self, request: OwnedObjectPath, _window_id: &str, _activation_token: &str, collection_name: &str, #[zbus(header)] header: Header<'_>) -> zbus::fdo::Result<()> {
        Self::start("create", &header, &request, collection_name)
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let conn = match zbus::connection::Builder::session().and_then(|b| b.serve_at(PATH, Prompter)).and_then(|b| b.name(NAME)) {
        Ok(b) => b.build().await,
        Err(e) => Err(e),
    };
    match conn {
        Ok(conn) => {
            eprintln!("brasa-keyring-agent: ready");
            std::mem::forget(conn);
            std::future::pending::<()>().await;
        }
        Err(e) => {
            eprintln!("brasa-keyring-agent: {e}");
            std::process::exit(1);
        }
    }
}
