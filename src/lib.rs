//! SigmaOS-user-daemon-2 — user manager runtime inspection.
//!
//! Inspects the systemd --user manager instance: runtime dir,
//! user bus socket, cgroup path, and unit states via
//! `systemctl --user` (library-only API; CLI lives elsewhere).

use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct UserManager {
    pub user: String,
    pub uid: u32,
    pub runtime_dir: PathBuf,
    pub bus_socket: PathBuf,
    pub cgroup: PathBuf,
    pub unit_dirs: Vec<PathBuf>,
}

/// Build a UserManager descriptor for uid/user.
pub fn describe(user: &str, uid: u32) -> UserManager {
    let rt = PathBuf::from(format!("/run/user/{uid}"));
    UserManager {
        user: user.to_string(),
        uid,
        bus_socket: rt.join("bus"),
        cgroup: PathBuf::from(format!("/sys/fs/cgroup/user.slice/user-{uid}.slice")),
        runtime_dir: rt.clone(),
        unit_dirs: vec![
            rt.join(".config/systemd/user"),
            PathBuf::from("/etc/systemd/user"),
            PathBuf::from("/usr/lib/systemd/user"),
        ],
    }
}

/// Is the user manager runtime dir present (manager running)?
pub fn manager_running(m: &UserManager) -> bool {
    m.bus_socket.exists()
}

/// Linger flag: /var/lib/systemd/linger/<user>.
pub fn linger_enabled(user: &str, var_lib: &Path) -> bool {
    var_lib.join("systemd/linger").join(user).exists()
}

/// Unit files visible to this manager (dedup by name, first dir wins
/// per systemd precedence: runtime > /etc > /usr/lib).
pub fn visible_units(m: &UserManager) -> Vec<String> {
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for dir in &m.unit_dirs {
        let Ok(rd) = std::fs::read_dir(dir) else {
            continue;
        };
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if matches!(
                n.rsplit('.').next(),
                Some("service" | "timer" | "socket" | "path" | "target")
            ) && seen.insert(n.clone())
            {
                out.push(n);
            }
        }
    }
    out.sort();
    out
}

/// Parse `systemctl --user list-units --type=service --no-legend`.
pub fn parse_list_units(text: &str) -> Vec<(String, String, String)> {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() < 4 {
                return None;
            }
            Some((f[0].to_string(), f[2].to_string(), f[3].to_string()))
        })
        .collect()
}

/// `systemctl --user` backend wrapper.
pub fn user_systemctl(args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new("systemctl")
        .arg("--user")
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t_describe_paths() {
        let m = describe("alice", 1000);
        assert_eq!(m.runtime_dir, PathBuf::from("/run/user/1000"));
        assert_eq!(m.bus_socket, PathBuf::from("/run/user/1000/bus"));
        assert_eq!(
            m.cgroup,
            PathBuf::from("/sys/fs/cgroup/user.slice/user-1000.slice")
        );
        assert_eq!(m.unit_dirs.len(), 3);
    }

    #[test]
    fn visible_units_dedup() {
        let root = std::env::temp_dir().join(format!("sigmaos-udm-{}", std::process::id()));
        let d1 = root.join("a");
        let d2 = root.join("b");
        std::fs::create_dir_all(&d1).unwrap();
        std::fs::create_dir_all(&d2).unwrap();
        std::fs::write(d1.join("x.service"), "").unwrap();
        std::fs::write(d2.join("x.service"), "").unwrap(); // shadowed
        std::fs::write(d2.join("y.timer"), "").unwrap();
        let m = UserManager {
            user: "u".into(),
            uid: 0,
            runtime_dir: root.clone(),
            bus_socket: root.join("bus"),
            cgroup: root.clone(),
            unit_dirs: vec![d1, d2],
        };
        let v = visible_units(&m);
        assert_eq!(v, vec!["x.service", "y.timer"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn t_parse_list_units() {
        let t = "foo.service loaded active running Foo\nbar.timer loaded active waiting Bar\n";
        let v = parse_list_units(t);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].0, "foo.service");
        assert_eq!(v[0].1, "active");
    }
}
