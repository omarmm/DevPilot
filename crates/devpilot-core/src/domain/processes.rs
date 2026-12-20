//! Detection of database servers started outside APT/systemd (read-only).

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnmanagedProcess {
    pub pid: u32,
    pub name: &'static str,
    pub binary: String,
    pub port: u16,
    pub datadir: Option<String>,
    pub socket: Option<String>,
}

const KNOWN: &[(&str, &str, u16)] = &[
    ("mysqld", "MySQL-compatible server", 3306),
    ("mariadbd", "MariaDB server", 3306),
    ("postgres", "PostgreSQL server", 5432),
    ("redis-server", "Redis server", 6379),
];
const IGNORED: &[&str] = &[
    "bash", "sh", "dash", "zsh", "fish", "grep", "tail", "ps", "sudo", "pkexec",
];

fn basename(token: &str) -> &str {
    token.rsplit('/').next().unwrap_or(token)
}

/// Split a `ps -eo pid=,args=` argument string. `ps` does not quote arguments, so
/// whitespace splitting matches what the kernel exposes; quotes are stripped.
fn tokens(args: &str) -> Vec<String> {
    args.split_whitespace()
        .map(|t| t.trim_matches(|c| c == '"' || c == '\'').to_string())
        .collect()
}

/// Parse `ps -eo pid=,args=` output into server processes.
pub fn parse_ps(output: &str) -> Vec<UnmanagedProcess> {
    let mut found = Vec::new();
    for line in output.lines() {
        let line = line.trim();
        let Some((pid, args)) = line.split_once(char::is_whitespace) else {
            continue;
        };
        let Ok(pid) = pid.parse::<u32>() else {
            continue;
        };
        let tokens = tokens(args);
        let Some(first) = tokens.first() else {
            continue;
        };
        let first_name = basename(first).to_lowercase();
        if IGNORED.contains(&first_name.as_str()) {
            continue;
        }
        let Some((index, &(_, name, default_port))) =
            tokens.iter().enumerate().find_map(|(i, t)| {
                let base = basename(t);
                KNOWN
                    .iter()
                    .find(|(bin, _, _)| *bin == base)
                    .map(|k| (i, k))
            })
        else {
            continue;
        };
        // Accept the binary itself, or a dynamic loader launching it.
        if index != 0 && !first_name.starts_with("ld-") {
            continue;
        }
        let option = |key: &str| -> Option<String> {
            let prefix = format!("{key}=");
            tokens.iter().enumerate().find_map(|(i, t)| {
                if let Some(value) = t.strip_prefix(&prefix) {
                    Some(value.to_string())
                } else if t == key {
                    tokens.get(i + 1).cloned()
                } else {
                    None
                }
            })
        };
        let port = option("--port")
            .and_then(|p| p.parse().ok())
            .unwrap_or(default_port);
        found.push(UnmanagedProcess {
            pid,
            name,
            binary: tokens[index].clone(),
            port,
            datadir: option("--datadir").filter(|s| !s.is_empty()),
            socket: option("--socket").filter(|s| !s.is_empty()),
        });
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported from tests/test_database_servers.py
    #[test]
    fn detects_loader_started_mysql_and_its_data_paths() {
        let ps = "4242 /lib64/ld-linux-x86-64.so.2 /opt/mysql/bin/mysqld --datadir=/tmp/mysql-data --socket=/tmp/mysql.sock --port=3307\n";
        let found = parse_ps(ps);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].pid, 4242);
        assert_eq!(found[0].port, 3307);
        assert_eq!(found[0].datadir.as_deref(), Some("/tmp/mysql-data"));
        assert_eq!(found[0].socket.as_deref(), Some("/tmp/mysql.sock"));
    }

    #[test]
    fn ignores_shell_wrapper_that_only_mentions_mysqld() {
        assert!(parse_ps("99 bash -c mysqld --datadir=/x\n100 grep mysqld\n").is_empty());
    }

    #[test]
    fn detects_regular_postgres_and_redis_processes() {
        let ps = "10 /usr/lib/postgresql/16/bin/postgres -D /var/lib/postgresql/16/main\n11 redis-server *:6380 --port 6380\n";
        let found = parse_ps(ps);
        assert_eq!(
            found.iter().map(|p| p.port).collect::<Vec<_>>(),
            vec![5432, 6380]
        );
    }
}
