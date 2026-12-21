use std::sync::LazyLock;
use regex::Regex;
use url::Url;

use crate::models::{LinkCommandInfo, LinkInfo};

static URL_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)https?://[^\s<>"'，。；、）】」《》]+"#).unwrap());

static DOMAIN_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^[a-z0-9-]+(\.[a-z0-9-]+)+(:\d+)?(/|$)").unwrap());

static SHELL_SPECIAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"([\\'"$`&?*()\[\]{};<>|~#! \t\n\r])"#).unwrap());

const NETEASE_HOSTS: &[&str] = &[
    "music.163.com",
    "st.music.163.com",
    "y.music.163.com",
    "163cn.tv",
    "interface.music.163.com",
];

fn strip_wrapping(text: &str) -> String {
    text.trim()
        .trim_start_matches(['<', '(', '"', '\'', '“', '”', '‘', '’'])
        .trim_end_matches(['>', ')', '"', '\'', '“', '”', '‘', '’', '，', '。', '；', ',', '.', ';'])
        .trim()
        .to_string()
}

pub fn extract_url(raw: &str) -> Option<String> {
    let text = raw.trim();
    if text.is_empty() {
        return None;
    }

    let mut candidate = URL_PATTERN
        .find(text)
        .map(|m| m.as_str().to_string())
        .unwrap_or_else(|| text.to_string());
    candidate = strip_wrapping(&candidate);

    if !candidate.to_ascii_lowercase().starts_with("http://")
        && !candidate.to_ascii_lowercase().starts_with("https://")
    {
        if DOMAIN_PATTERN.is_match(&candidate) {
            candidate = format!("https://{}", candidate);
        } else {
            return None;
        }
    }

    let parsed = Url::parse(&candidate).ok()?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return None;
    }
    Some(parsed.to_string())
}

pub fn is_netease_url(raw_url: &str) -> bool {
    let Ok(parsed) = Url::parse(raw_url) else {
        return false;
    };
    let Some(host) = parsed.host_str().map(|h| h.to_ascii_lowercase()) else {
        return false;
    };
    NETEASE_HOSTS
        .iter()
        .any(|allowed| host == *allowed || host.ends_with(&format!(".{}", allowed)))
        || host.ends_with(".music.163.com")
        || host.ends_with(".163cn.tv")
}

/// 按 Android 端 sh/mksh 规则逐字符反斜杠转义：`&` -> `\&`、`?` -> `\?`、`#` -> `\#`
pub fn escape_for_remote_shell(value: &str) -> String {
    SHELL_SPECIAL.replace_all(value, r"\$1").to_string()
}

pub fn build_open_args(url: &str) -> Vec<String> {
    vec![
        "am".to_string(),
        "start".to_string(),
        "-a".to_string(),
        "android.intent.action.VIEW".to_string(),
        "-d".to_string(),
        escape_for_remote_shell(url),
    ]
}

pub fn build_command_preview(serial: Option<&str>, url: &str) -> String {
    let serial_part = serial
        .map(|s| format!("-s {} ", s))
        .unwrap_or_default();
    format!(
        "adb {}shell am start -a android.intent.action.VIEW -d \"{}\"",
        serial_part,
        escape_for_remote_shell(url)
    )
}

pub fn inspect(raw: &str, serial: Option<&str>) -> LinkInfo {
    let Some(url) = extract_url(raw) else {
        return LinkInfo {
            ok: false,
            url: None,
            netease: false,
            message: "没有识别到可用的 http(s) 链接".to_string(),
            command: None,
        };
    };

    let netease = is_netease_url(&url);
    let command = serial.map(|s| build_command_preview(Some(s), &url));
    LinkInfo {
        ok: true,
        url: Some(url),
        netease,
        message: if netease {
            "识别到网易云链接".to_string()
        } else {
            "这是普通网页链接（不是网易云域名，仍可打开）".to_string()
        },
        command,
    }
}

pub fn command_info(raw: &str, serial: Option<&str>) -> Result<LinkCommandInfo, String> {
    let info = inspect(raw, serial);
    let Some(url) = info.url else {
        return Err(info.message);
    };
    Ok(LinkCommandInfo {
        command: build_command_preview(serial, &url),
        args: build_open_args(&url),
        url,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_and_escape() {
        let text = "邀请你一起听歌 https://st.music.163.com/listen-together/multishare/index.html?roomId=abc&inviterUid=123&isFLT=false，快来！";
        let url = extract_url(text).unwrap();
        assert!(is_netease_url(&url));
        let escaped = escape_for_remote_shell(&url);
        assert!(escaped.contains(r"\&inviterUid=123"));
        assert!(escaped.contains(r"\?roomId=abc"));
    }
}
