use serde_json::Value;

fn extract_https_host(line: &str, predicate: impl Fn(&str) -> bool) -> Option<String> {
    let idx = line.find("https://")?;
    let rest = &line[idx + 8..];
    let host = rest
        .split(|c: char| c.is_whitespace() || c == '/' || c == '\x1b')
        .next()?;
    if predicate(host) {
        Some(host.to_string())
    } else {
        None
    }
}

pub fn parse_bore_hello_port(json_str: &str) -> Option<u16> {
    let v: Value = serde_json::from_str(json_str).ok()?;
    v.get("Hello")?.as_u64().and_then(|p| u16::try_from(p).ok())
}

pub fn parse_bore_connection_uuid(json_str: &str) -> Option<String> {
    let v: Value = serde_json::from_str(json_str).ok()?;
    v.get("Connection")?.as_str().map(ToString::to_string)
}

pub fn parse_trycloudflare_host(line: &str) -> Option<String> {
    extract_https_host(line, |h| h.ends_with(".trycloudflare.com"))
}

pub fn parse_serveo_https_host(line: &str) -> Option<String> {
    extract_https_host(line, |h| h.contains(".serveo"))
}

pub fn parse_localhost_run_host(line: &str) -> Option<String> {
    extract_https_host(line, |h| h.ends_with(".lhr.life"))
}

pub fn parse_tunnl_gg_host(line: &str) -> Option<String> {
    extract_https_host(line, |h| h.ends_with(".tunnl.gg"))
}

pub fn parse_pinggy_tcp_url(line: &str) -> Option<(String, u16)> {
    let idx = line.find("tcp://")?;
    let rest = &line[idx + 6..];
    let token = rest.split_whitespace().next()?;
    let (host, port_str) = token.rsplit_once(':')?;
    let port: u16 = port_str.parse().ok()?;
    if host.is_empty() || port == 0 {
        return None;
    }
    Some((host.to_string(), port))
}

pub fn parse_localtunnel_json(json_str: &str) -> Option<(String, u16)> {
    let v: Value = serde_json::from_str(json_str).ok()?;
    let url = v.get("url")?.as_str()?;
    let host = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let host = host.split('/').next()?;
    let port = v.get("port")?.as_u64().and_then(|p| u16::try_from(p).ok())?;
    if host.is_empty() || port == 0 {
        return None;
    }
    Some((host.to_string(), port))
}

#[allow(dead_code)]
pub fn parse_serveo_tcp_url(line: &str) -> Option<(String, u16)> {
    let idx = line.find("serveo.net:")?;
    let rest = &line[idx..];
    let token = rest.split_whitespace().next()?;
    let (host, port_str) = token.rsplit_once(':')?;
    let port: u16 = port_str.parse().ok()?;
    if port == 0 {
        return None;
    }
    Some((host.to_string(), port))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pinggy_bore_cloudflare_and_serveo_outputs() {
        let (h, p) =
            parse_pinggy_tcp_url("tcp://djpla-158-140-180-17.run.pinggy-free.link:34893").unwrap();
        assert_eq!(h, "djpla-158-140-180-17.run.pinggy-free.link");
        assert_eq!(p, 34893);

        assert_eq!(parse_bore_hello_port(r#"{"Hello":41234}"#), Some(41234));
        assert_eq!(
            parse_bore_connection_uuid(r#"{"Connection":"abc-123"}"#).as_deref(),
            Some("abc-123")
        );
        assert_eq!(
            parse_trycloudflare_host("INF |  https://demo-xyz.trycloudflare.com  |").as_deref(),
            Some("demo-xyz.trycloudflare.com")
        );
        assert_eq!(
            parse_serveo_https_host("Forwarding HTTP traffic from https://abc.serveousercontent.com").as_deref(),
            Some("abc.serveousercontent.com")
        );
        assert_eq!(
            parse_tunnl_gg_host("Tunnel ready: https://xyz.tunnl.gg/").as_deref(),
            Some("xyz.tunnl.gg")
        );
        assert_eq!(
            parse_localhost_run_host("ready https://demo.lhr.life").as_deref(),
            Some("demo.lhr.life")
        );
        assert_eq!(
            parse_serveo_tcp_url("Forwarding TCP connections from serveo.net:45123"),
            Some(("serveo.net".to_string(), 45123))
        );
    }

    #[test]
    fn parses_localtunnel_json_and_rejects_malformed_inputs() {
        assert_eq!(
            parse_localtunnel_json(r#"{"url":"https://cool-cat.loca.lt","port":41234}"#),
            Some(("cool-cat.loca.lt".to_string(), 41234))
        );
        assert_eq!(parse_localtunnel_json(r#"{"url":"https://cool-cat.loca.lt","port":0}"#), None);
        assert_eq!(parse_localtunnel_json("not-json"), None);
        assert_eq!(parse_pinggy_tcp_url("tcp://bad-host:0"), None);
        assert_eq!(parse_trycloudflare_host("https://evil.example.com"), None);
        assert_eq!(
            parse_serveo_https_host("https://test.serveo.net\x1b[0m").as_deref(),
            Some("test.serveo.net")
        );
    }
}
