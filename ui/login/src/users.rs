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

#[cfg(test)]
mod tests {
    use super::*;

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
