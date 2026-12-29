//! Pure-Rust RFC 4180 CSV parser & serializer for password import/export.
//! Supports header aliases from Chrome, Safari, Firefox, Edge, Bitwarden, and 1Password.

use crate::native::SavedCredential;
use url::Url;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsvCredentialRow {
    pub host: String,
    pub username: String,
    pub password: String,
    pub is_https: bool,
}

fn parse_csv_records(raw: &str) -> Vec<Vec<String>> {
    let input = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let mut records = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut chars = input.chars().peekable();
    let mut in_quotes = false;

    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
        } else {
            match c {
                '"' if field.is_empty() => in_quotes = true,
                ',' => {
                    row.push(std::mem::take(&mut field));
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    row.push(std::mem::take(&mut field));
                    if row.iter().any(|s| !s.is_empty()) {
                        records.push(std::mem::take(&mut row));
                    } else {
                        row.clear();
                    }
                }
                '\n' => {
                    row.push(std::mem::take(&mut field));
                    if row.iter().any(|s| !s.is_empty()) {
                        records.push(std::mem::take(&mut row));
                    } else {
                        row.clear();
                    }
                }
                _ => field.push(c),
            }
        }
    }

    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        if row.iter().any(|s| !s.is_empty()) {
            records.push(row);
        }
    }
    records
}

fn normalize_host_and_scheme(raw: &str) -> Option<(String, bool)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    let parsed = Url::parse(&candidate).ok()?;
    let host = parsed.host_str()?.trim().to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    Some((host, parsed.scheme() != "http"))
}

pub fn parse_credentials_csv(raw: &str) -> Vec<CsvCredentialRow> {
    let records = parse_csv_records(raw);
    if records.is_empty() {
        return Vec::new();
    }
    let header: Vec<String> = records[0]
        .iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .collect();

    let find_col = |aliases: &[&str]| -> Option<usize> {
        header
            .iter()
            .position(|h| aliases.iter().any(|a| h == a))
    };

    let url_col = find_col(&["url", "website", "login_uri", "origin", "uri", "hostname"]);
    let user_col = find_col(&["username", "login_username", "user", "email", "login"]);
    let pass_col = find_col(&["password", "login_password", "pass"]);
    let name_col = find_col(&["name", "title"]);

    let (Some(user_idx), Some(pass_idx)) = (user_col, pass_col) else {
        return Vec::new();
    };
    if url_col.is_none() && name_col.is_none() {
        return Vec::new();
    }

    let mut out = Vec::new();
    for row in records.into_iter().skip(1) {
        let raw_url = url_col
            .and_then(|i| row.get(i))
            .map(|s| s.as_str())
            .filter(|s| !s.trim().is_empty())
            .or_else(|| name_col.and_then(|i| row.get(i)).map(|s| s.as_str()))
            .unwrap_or("");
        let Some((host, is_https)) = normalize_host_and_scheme(raw_url) else {
            continue;
        };
        let username = row.get(user_idx).map(|s| s.trim()).unwrap_or("").to_string();
        let password = row.get(pass_idx).cloned().unwrap_or_default();
        if username.is_empty() || password.is_empty() {
            continue;
        }
        out.push(CsvCredentialRow {
            host,
            username,
            password,
            is_https,
        });
    }
    out
}

fn escape_csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

pub fn format_credentials_csv(items: &[SavedCredential]) -> String {
    let mut out = String::from("name,url,username,password\n");
    for item in items {
        let host = item.host.trim();
        let url = if host.contains("://") {
            host.to_string()
        } else {
            format!("https://{host}")
        };
        out.push_str(&escape_csv_field(host));
        out.push(',');
        out.push_str(&escape_csv_field(&url));
        out.push(',');
        out.push_str(&escape_csv_field(&item.username));
        out.push(',');
        out.push_str(&escape_csv_field(&item.password));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_chrome_and_bitwarden_csv_with_quotes_and_bom() {
        let chrome = "\u{feff}name,url,username,password\n\
GitHub,https://github.com/login,octocat,\"p@ss,w\"\"ord\"\n\
Local,http://localhost:3000/login,dev,secret\n";
        let rows = parse_credentials_csv(chrome);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].host, "github.com");
        assert_eq!(rows[0].username, "octocat");
        assert_eq!(rows[0].password, "p@ss,w\"ord");
        assert!(rows[0].is_https);
        assert_eq!(rows[1].host, "localhost");
        assert!(!rows[1].is_https);

        let bw = "folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password\n\
,,login,Example,,,0,https://example.org/app,alice@example.org,\"line1\nline2\"\n";
        let bw_rows = parse_credentials_csv(bw);
        assert_eq!(bw_rows.len(), 1);
        assert_eq!(bw_rows[0].host, "example.org");
        assert_eq!(bw_rows[0].password, "line1\nline2");
    }

    #[test]
    fn formats_and_roundtrips_credentials_csv() {
        let creds = vec![SavedCredential {
            host: "example.com".into(),
            username: "user,1".into(),
            password: "a\"b,c".into(),
        }];
        let csv = format_credentials_csv(&creds);
        let reparsed = parse_credentials_csv(&csv);
        assert_eq!(reparsed.len(), 1);
        assert_eq!(reparsed[0].host, "example.com");
        assert_eq!(reparsed[0].username, "user,1");
        assert_eq!(reparsed[0].password, "a\"b,c");
    }
}
