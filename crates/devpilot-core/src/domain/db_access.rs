//! Builders for scoped database accounts. Passwords travel on stdin, never argv.

use std::sync::LazyLock;

use regex::Regex;

use crate::error::{CoreError, CoreResult};

static USERNAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_]{1,32}$").unwrap());
static MYSQL_DB: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_]{1,64}$").unwrap());
static PG_DB: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_]{1,63}$").unwrap());
static REDIS_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9:_*.-]{1,128}$").unwrap());

pub fn validate_credentials(username: &str, password: &str) -> CoreResult<()> {
    if !USERNAME.is_match(username) {
        return Err(CoreError::invalid(
            "Username must contain 1–32 letters, digits, or underscores.",
        ));
    }
    let len = password.chars().count();
    if !(12..=128).contains(&len) {
        return Err(CoreError::invalid(
            "Password must be between 12 and 128 characters.",
        ));
    }
    Ok(())
}

fn reject_control(value: &str) -> CoreResult<()> {
    if value.chars().any(|c| (c as u32) < 32 || c as u32 == 127) {
        return Err(CoreError::invalid("Control characters are not allowed."));
    }
    Ok(())
}

/// MySQL literal that is safe with and without `NO_BACKSLASH_ESCAPES`.
pub fn mysql_literal(value: &str) -> CoreResult<String> {
    reject_control(value)?;
    Ok(format!(
        "'{}'",
        value.replace('\\', "\\\\").replace('\'', "''")
    ))
}

/// Standard SQL literal (PostgreSQL with standard_conforming_strings).
pub fn sql_literal(value: &str) -> CoreResult<String> {
    reject_control(value)?;
    Ok(format!("'{}'", value.replace('\'', "''")))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MysqlScope<'a> {
    Database(&'a str),
    Admin,
}

pub fn mysql_create_user(
    username: &str,
    password: &str,
    scope: MysqlScope<'_>,
) -> CoreResult<String> {
    validate_credentials(username, password)?;
    let account = format!("{}@'127.0.0.1'", mysql_literal(username)?);
    let grant = match scope {
        MysqlScope::Admin => format!(
            "GRANT ALL PRIVILEGES ON *.* TO {account} WITH GRANT OPTION;\nGRANT CREATE USER ON *.* TO {account} WITH GRANT OPTION;"
        ),
        MysqlScope::Database(db) => {
            if !MYSQL_DB.is_match(db) {
                return Err(CoreError::invalid(
                    "Database name must contain 1–64 letters, digits, or underscores.",
                ));
            }
            format!("GRANT ALL PRIVILEGES ON `{db}`.* TO {account};")
        }
    };
    Ok(format!(
        "CREATE USER {account} IDENTIFIED BY {};\n{grant}\nFLUSH PRIVILEGES;\n",
        mysql_literal(password)?
    ))
}

pub fn postgres_create_role(username: &str, password: &str, database: &str) -> CoreResult<String> {
    validate_credentials(username, password)?;
    if !PG_DB.is_match(database) {
        return Err(CoreError::invalid(
            "Database name must contain 1–63 letters, digits, or underscores.",
        ));
    }
    let role = format!("\"{username}\"");
    let db = format!("\"{database}\"");
    Ok(format!(
        "CREATE ROLE {role} WITH LOGIN PASSWORD {};\nGRANT CONNECT ON DATABASE {db} TO {role};\nGRANT USAGE, CREATE ON SCHEMA public TO {role};\nGRANT ALL PRIVILEGES ON ALL TABLES IN SCHEMA public TO {role};\nGRANT ALL PRIVILEGES ON ALL SEQUENCES IN SCHEMA public TO {role};\n",
        sql_literal(password)?
    ))
}

/// RESP-encoded `ACL SETUSER` for a non-admin application user.
pub fn redis_acl_setuser(username: &str, password: &str, key_pattern: &str) -> CoreResult<String> {
    validate_credentials(username, password)?;
    if !REDIS_PATTERN.is_match(key_pattern) || key_pattern.starts_with('*') {
        return Err(CoreError::invalid(
            "Key pattern must start with a literal prefix and may contain letters, digits, colon, underscore, dot, hyphen, and *.",
        ));
    }
    let args = [
        "ACL".to_string(),
        "SETUSER".into(),
        username.into(),
        "reset".into(),
        "on".into(),
        format!(">{password}"),
        format!("~{key_pattern}"),
        "+@read".into(),
        "+@write".into(),
        "+@connection".into(),
        "+@transaction".into(),
    ];
    let mut out = format!("*{}\r\n", args.len());
    for arg in &args {
        out.push_str(&format!("${}\r\n{arg}\r\n", arg.len()));
    }
    Ok(out)
}

pub fn redis_user_exists(acl_list: &str, username: &str) -> bool {
    acl_list
        .lines()
        .any(|l| l == format!("user {username}") || l.starts_with(&format!("user {username} ")))
}

/// Error count reported by `redis-cli --pipe` (fixes legacy defect D-1).
pub fn redis_pipe_errors(transcript: &str) -> Option<u32> {
    static ERRORS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"errors:\s*(\d+)").unwrap());
    ERRORS.captures(transcript).and_then(|c| c[1].parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mysql_user_is_scoped_to_database() {
        let sql = mysql_create_user(
            "app_dev",
            "a-strong-password-123",
            MysqlScope::Database("sandbox"),
        )
        .unwrap();
        assert!(sql.contains("CREATE USER 'app_dev'@'127.0.0.1'"));
        assert!(sql.contains("GRANT ALL PRIVILEGES ON `sandbox`.*"));
        assert!(!sql.contains("ON *.*"));
    }

    #[test]
    fn mysql_admin_is_explicit() {
        let sql = mysql_create_user("admin_x", "a-strong-password-123", MysqlScope::Admin).unwrap();
        assert!(sql.contains("GRANT CREATE USER ON *.*"));
    }

    #[test]
    fn mysql_escaping_is_mode_independent() {
        let sql = mysql_create_user("u", "pass'word\\123456", MysqlScope::Admin).unwrap();
        assert!(sql.contains("'pass''word\\\\123456'"));
        assert!(!sql.contains("\\'"));
        assert!(mysql_create_user("bad'user", "a-strong-password-123", MysqlScope::Admin).is_err());
        assert!(mysql_create_user("u", "short", MysqlScope::Admin).is_err());
        assert!(
            mysql_create_user("u", "a-strong-password-123", MysqlScope::Database("x;drop"))
                .is_err()
        );
    }

    #[test]
    fn postgres_role_is_scoped() {
        let sql = postgres_create_role("app", "it's-a-long-password", "shop").unwrap();
        assert!(sql.contains("PASSWORD 'it''s-a-long-password'"));
        assert!(sql.contains("GRANT CONNECT ON DATABASE \"shop\" TO \"app\""));
        assert!(postgres_create_role("app", "a-strong-password", "bad name").is_err());
    }

    #[test]
    fn redis_acl_is_limited_and_encoded() {
        let resp = redis_acl_setuser("app", "a-strong-password", "app:*").unwrap();
        assert!(resp.starts_with("*11\r\n$3\r\nACL\r\n"));
        assert!(resp.contains("~app:*"));
        assert!(!resp.contains("+@all"));
        assert!(redis_acl_setuser("app", "a-strong-password", "*").is_err());
        assert!(redis_acl_setuser("app", "a-strong-password", "a b").is_err());
    }

    #[test]
    fn redis_user_detection_is_exact() {
        let list = "user default on nopass ~* &* +@all\nuser app_2 on ~x\n";
        assert!(redis_user_exists(list, "default"));
        assert!(!redis_user_exists(list, "app"));
    }

    #[test]
    fn redis_pipe_errors_parse_real_output() {
        assert_eq!(
            redis_pipe_errors("Last reply received from server.\nerrors: 0, replies: 1"),
            Some(0)
        );
        assert_eq!(redis_pipe_errors("nothing"), None);
    }
}
