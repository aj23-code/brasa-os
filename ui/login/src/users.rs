//! People who can log in, from /etc/passwd.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct User {
    pub name: String,
    /// Their full name if set, else the user name.
    pub full_name: String,
    pub uid: u32,
}

impl User {
    /// The first letter of their name, for the round badge.
    pub fn initial(&self) -> String {
        self.full_name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default()
    }

    /// The picture they chose in Settings (AccountsService keeps it, with no
    /// file extension, so it is read as bytes and the format guessed). Read
    /// once and kept, so the screen doesn't load it on every frame.
    pub fn picture(&self) -> Option<iced::widget::image::Handle> {
        thread_local! {
            static PICTURES: std::cell::RefCell<std::collections::HashMap<String, Option<iced::widget::image::Handle>>> = Default::default();
        }
        PICTURES.with(|p| {
            p.borrow_mut()
                .entry(self.name.clone())
                .or_insert_with(|| std::fs::read(std::path::Path::new("/var/lib/AccountsService/icons").join(&self.name)).ok().map(iced::widget::image::Handle::from_bytes))
                .clone()
        })
    }
}

/// People's accounts: ordinary user ids (1000 to 59999) with a login shell.
pub fn parse_passwd(text: &str) -> Vec<User> {
    text.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split(':').collect();
            if f.len() < 7 {
                return None;
            }
            let uid: u32 = f[2].parse().ok()?;
            let shell = f[6];
            if !(1000..60000).contains(&uid) || shell.ends_with("nologin") || shell.ends_with("/false") || shell.is_empty() {
                return None;
            }
            let gecos = f[4].split(',').next().unwrap_or("").trim();
            let full_name = if gecos.is_empty() { f[0].to_string() } else { gecos.to_string() };
            Some(User { name: f[0].to_string(), full_name, uid })
        })
        .collect()
}

pub fn login_users() -> Vec<User> {
    std::fs::read_to_string("/etc/passwd").map(|t| parse_passwd(&t)).unwrap_or_default()
}

/// The person running this program.
pub fn current() -> User {
    // SAFETY: getuid never fails.
    let uid = unsafe { libc::getuid() };
    let all = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    all.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split(':').collect();
            (f.len() >= 5 && f[2].parse() == Ok(uid)).then(|| {
                let gecos = f[4].split(',').next().unwrap_or("").trim();
                User { name: f[0].to_string(), full_name: if gecos.is_empty() { f[0].to_string() } else { gecos.to_string() }, uid }
            })
        })
        .next()
        .unwrap_or_else(|| {
            let name = std::env::var("USER").unwrap_or_default();
            User { full_name: name.clone(), name, uid }
        })
}

/// Any account by user id (root included), from passwd text.
pub fn by_uid_in(passwd: &str, uid: u32) -> Option<User> {
    passwd.lines().find_map(|line| {
        let f: Vec<&str> = line.split(':').collect();
        (f.len() >= 5 && f[2].parse() == Ok(uid)).then(|| {
            let gecos = f[4].split(',').next().unwrap_or("").trim();
            User { name: f[0].to_string(), full_name: if gecos.is_empty() { f[0].to_string() } else { gecos.to_string() }, uid }
        })
    })
}

/// The people in a group: those listed as its members and those whose main
/// group it is, from passwd and group text.
pub fn group_members_in(passwd: &str, group: &str, gid: u32) -> Vec<User> {
    let mut names: Vec<&str> = group
        .lines()
        .map(|l| l.split(':').collect::<Vec<_>>())
        .filter(|f| f.len() >= 4 && f[2].parse() == Ok(gid))
        .flat_map(|f| f[3].split(',').filter(|n| !n.is_empty()).collect::<Vec<_>>())
        .collect();
    names.extend(passwd.lines().map(|l| l.split(':').collect::<Vec<_>>()).filter(|f| f.len() >= 4 && f[3].parse() == Ok(gid)).map(|f| f[0]));
    let mut users: Vec<User> = Vec::new();
    for name in names {
        let found = passwd.lines().find(|l| l.split(':').next() == Some(name)).and_then(|l| l.split(':').nth(2)?.parse().ok()).and_then(|uid| by_uid_in(passwd, uid));
        if let Some(u) = found {
            if !users.contains(&u) {
                users.push(u);
            }
        }
    }
    users
}

/// The people who may approve: these users and the members of these groups,
/// once each, the person running this first.
pub fn approvers(uids: &[u32], gids: &[u32]) -> Vec<User> {
    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    let group = std::fs::read_to_string("/etc/group").unwrap_or_default();
    let mut users: Vec<User> = Vec::new();
    let found = uids.iter().filter_map(|&u| by_uid_in(&passwd, u)).chain(gids.iter().flat_map(|&g| group_members_in(&passwd, &group, g)));
    for u in found {
        if !users.contains(&u) {
            users.push(u);
        }
    }
    // SAFETY: getuid never fails.
    let me = unsafe { libc::getuid() };
    users.sort_by_key(|u| u.uid != me);
    users
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_approvers() {
        let passwd = "root:x:0:0:System administrator:/root:/bin/bash\n\
                      ana:x:1000:100:Ana Silva:/home/ana:/bin/bash\n\
                      bo:x:1001:1:Bo:/home/bo:/bin/bash\n";
        let group = "wheel:x:1:ana\nusers:x:100:\n";
        assert_eq!(by_uid_in(passwd, 0).unwrap().full_name, "System administrator");
        let wheel: Vec<String> = group_members_in(passwd, group, 1).into_iter().map(|u| u.name).collect();
        assert_eq!(wheel, ["ana", "bo"]);
        assert!(group_members_in(passwd, group, 7).is_empty());
    }

    #[test]
    fn only_people_with_a_shell() {
        let passwd = "root:x:0:0:System administrator:/root:/run/current-system/sw/bin/bash\n\
                      ana:x:1000:100:Ana Silva,,,:/home/ana:/run/current-system/sw/bin/bash\n\
                      bo:x:1001:100::/home/bo:/bin/zsh\n\
                      greeter:x:999:999::/var/empty:/run/current-system/sw/bin/nologin\n\
                      nobody:x:65534:65534:Unprivileged:/var/empty:/run/current-system/sw/bin/nologin\n";
        let users = parse_passwd(passwd);
        assert_eq!(users.len(), 2);
        assert_eq!(users[0].full_name, "Ana Silva");
        assert_eq!(users[1].full_name, "bo");
        assert_eq!(users[0].initial(), "A");
    }
}
