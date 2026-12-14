//! People's accounts, through AccountsService (`org.freedesktop.Accounts`,
//! the system service KDE and other desktops use): list them, add and remove
//! them, and change a name, picture, account type or password. Changes that
//! need administrator rights go through polkit, so Brasa's admin prompt asks.
//!
//! Passwords are hashed here (SHA-512 crypt, as /etc/shadow keeps them)
//! before they are sent; the plain password never leaves this program.

use zbus::zvariant::OwnedObjectPath;

use crate::util::{self, get_bool, get_string};

const ACCOUNTS: &str = "org.freedesktop.Accounts";
const PATH: &str = "/org/freedesktop/Accounts";
const USER: &str = "org.freedesktop.Accounts.User";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Account {
    pub path: String,
    pub uid: u64,
    /// The login name.
    pub user_name: String,
    /// The name people see; may be empty.
    pub real_name: String,
    /// Administrator (in the wheel group).
    pub admin: bool,
    /// Their picture, if they chose one.
    pub icon: Option<String>,
    /// Can't log in (no password set yet, or locked).
    pub locked: bool,
    /// The person using this program.
    pub me: bool,
}

impl Account {
    /// What to call them.
    pub fn name(&self) -> &str {
        if self.real_name.trim().is_empty() { &self.user_name } else { &self.real_name }
    }
}

fn bus_error(e: impl std::fmt::Display) -> zbus::Error {
    zbus::Error::Failure(e.to_string())
}

/// Turn "Ada Lovelace" into a login name, "ada".
pub fn user_name_for(real_name: &str) -> String {
    let first = real_name.split_whitespace().next().unwrap_or("");
    let name: String = first.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    name.trim_start_matches(|c: char| c.is_ascii_digit() || c == '-').chars().take(32).collect()
}

/// A login name useradd will take: starts with a letter, then letters,
/// digits, - or _, at most 32 characters.
pub fn user_name_fits(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase()) && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_') && name.len() <= 32
}

/// What is wrong with a new password, if anything.
pub fn password_problem(password: &str, again: &str) -> Option<&'static str> {
    if password.chars().count() < 8 {
        Some("Use at least 8 characters.")
    } else if password != again {
        Some("The two passwords don't match.")
    } else {
        None
    }
}

/// Call AccountsService, letting polkit ask for a password (the admin
/// prompt) if the change needs one. Without the flag it would just say no.
async fn ask<B, R>(path: &str, iface: &str, method: &str, body: &B) -> zbus::Result<Option<R>>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
    R: for<'d> zbus::zvariant::DynamicDeserialize<'d>,
{
    let conn = util::system().await.ok_or(bus_error("no system bus"))?;
    let proxy = zbus::Proxy::new(&conn, ACCOUNTS, path.to_string(), iface.to_string()).await?;
    proxy.call_with_flags(method, zbus::proxy::MethodFlags::AllowInteractiveAuth.into(), body).await
}

fn crypt(password: &str) -> zbus::Result<String> {
    sha_crypt::sha512_simple(password, &sha_crypt::Sha512Params::default()).map_err(|e| bus_error(format!("{e:?}")))
}

async fn account(conn: &zbus::Connection, path: &str, my_uid: u64) -> Account {
    let p = util::props(conn, ACCOUNTS, path, USER).await;
    let uid = p.get("Uid").and_then(|v| u64::try_from(v).ok()).unwrap_or(0);
    let icon = get_string(&p, "IconFile");
    Account {
        path: path.to_string(),
        uid,
        user_name: get_string(&p, "UserName"),
        real_name: get_string(&p, "RealName"),
        admin: p.get("AccountType").and_then(|v| i32::try_from(v).ok()) == Some(1),
        icon: Some(icon).filter(|i| !i.is_empty() && std::path::Path::new(i).is_file()),
        locked: get_bool(&p, "Locked"),
        me: uid == my_uid,
    }
}

/// Everyone who can log in, you first, then by name.
pub async fn list() -> zbus::Result<Vec<Account>> {
    let conn = util::system().await.ok_or(bus_error("no system bus"))?;
    let reply = conn.call_method(Some(ACCOUNTS), PATH, Some(ACCOUNTS), "ListCachedUsers", &()).await?;
    let paths: Vec<OwnedObjectPath> = reply.body().deserialize()?;
    // SAFETY: getuid never fails.
    let me = unsafe { libc_getuid() } as u64;
    let mut out = Vec::new();
    for path in paths {
        out.push(account(&conn, path.as_str(), me).await);
    }
    // Make sure you are listed even before AccountsService caches you.
    if !out.iter().any(|a| a.me) {
        if let Ok(reply) = conn.call_method(Some(ACCOUNTS), PATH, Some(ACCOUNTS), "FindUserById", &(me as i64,)).await {
            if let Ok(path) = reply.body().deserialize::<OwnedObjectPath>() {
                out.push(account(&conn, path.as_str(), me).await);
            }
        }
    }
    out.sort_by(|a, b| b.me.cmp(&a.me).then(a.name().to_lowercase().cmp(&b.name().to_lowercase())));
    Ok(out)
}

extern "C" {
    #[link_name = "getuid"]
    fn libc_getuid() -> u32;
}

/// Add an account and give it its password.
pub async fn create(real_name: String, user_name: String, admin: bool, password: String) -> zbus::Result<()> {
    if !user_name_fits(&user_name) {
        return Err(bus_error("The user name should start with a letter and use only a-z, 0-9, - and _."));
    }
    let hashed = crypt(&password)?;
    let path: OwnedObjectPath = ask(PATH, ACCOUNTS, "CreateUser", &(user_name.as_str(), real_name.as_str(), admin as i32)).await?.ok_or(bus_error("no account made"))?;
    ask::<_, ()>(path.as_str(), USER, "SetPassword", &(hashed.as_str(), "")).await?;
    Ok(())
}

/// Remove an account, and its files too if asked.
pub async fn delete(account: Account, remove_files: bool) -> zbus::Result<()> {
    ask::<_, ()>(PATH, ACCOUNTS, "DeleteUser", &(account.uid as i64, remove_files)).await?;
    Ok(())
}

async fn call<B>(path: &str, method: &str, body: &B) -> zbus::Result<()>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    ask::<_, ()>(path, USER, method, body).await?;
    Ok(())
}

pub async fn set_real_name(account: Account, name: String) -> zbus::Result<()> {
    call(&account.path, "SetRealName", &(name.as_str(),)).await
}

/// Use a picture (AccountsService keeps its own copy).
pub async fn set_icon(account: Account, file: String) -> zbus::Result<()> {
    call(&account.path, "SetIconFile", &(file.as_str(),)).await
}

pub async fn set_admin(account: Account, admin: bool) -> zbus::Result<()> {
    call(&account.path, "SetAccountType", &(admin as i32,)).await
}

pub async fn set_password(account: Account, password: String) -> zbus::Result<()> {
    let hashed = crypt(&password)?;
    call(&account.path, "SetPassword", &(hashed.as_str(), "")).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_names_from_real_names() {
        assert_eq!(user_name_for("Ada Lovelace"), "ada");
        assert_eq!(user_name_for("  Zoë "), "zo");
        assert_eq!(user_name_for("3rd Kid"), "rd");
        assert!(user_name_fits("ada"));
        assert!(user_name_fits("ada-l_2"));
        assert!(!user_name_fits("Ada"));
        assert!(!user_name_fits("2ada"));
        assert!(!user_name_fits(""));
    }

    #[test]
    fn passwords_are_checked_and_hashed() {
        assert!(password_problem("short", "short").is_some());
        assert!(password_problem("long enough", "long enougH").is_some());
        assert_eq!(password_problem("long enough", "long enough"), None);
        let h = crypt("long enough").unwrap();
        assert!(h.starts_with("$6$"));
        assert!(sha_crypt::sha512_check("long enough", &h).is_ok());
        assert!(sha_crypt::sha512_check("wrong", &h).is_err());
    }
}
