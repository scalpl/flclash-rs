//! common/service_probe.dart: the services the dashboard checks, what the core
//! says of each, and the sources the outbound address is read from.
use crate::routed_probe::{Answer, Hit};
use serde_json::{json, Value};

pub const DIRECT: &str = "DIRECT";
/// Whatever the rules pick right now.
pub const ROUTED: &str = "";
const TIMEOUT: u64 = 10_000;
const IP_TIMEOUT: u64 = 6_000;

/// Ids match the checker names registered in core/service_check.go.
pub struct Target {
    pub id: &'static str,
    pub label: &'static str,
    pub icon: &'static str,
}

const fn target(id: &'static str, label: &'static str, icon: &'static str) -> Target {
    Target { id, label, icon }
}

pub const TARGETS: [Target; 13] = [
    target("google", "Google", "google"),
    target("github", "GitHub", "github"),
    target("youtube", "YouTube", "youtube"),
    target("chatgpt", "ChatGPT", "openai"),
    target("claude", "Claude", "claude"),
    target("gemini", "Gemini", "gemini"),
    target("netflix", "Netflix", "netflix"),
    target("disney-plus", "Disney+", "disneyplus"),
    target("prime-video", "Prime Video", "primevideo"),
    target("spotify", "Spotify", "spotify"),
    target("tiktok", "TikTok", "tiktok"),
    target("discord", "Discord", "discord"),
    target("bilibili", "Bilibili", "bilibili"),
];

/// orderServiceTargets: unknown and repeated ids dropped, the missing appended.
pub fn ordered(order: &[String]) -> Vec<&'static Target> {
    let mut targets: Vec<&'static Target> = Vec::new();
    for id in order.iter().map(String::as_str).chain(TARGETS.iter().map(|t| t.id)) {
        if let Some(target) = TARGETS.iter().find(|t| t.id == id) {
            if !targets.iter().any(|t| t.id == id) {
                targets.push(target);
            }
        }
    }
    targets
}

/// enabledServiceTargets: every service while all of them are off.
pub fn enabled(order: &[String], disabled: &[String]) -> Vec<&'static Target> {
    let targets = ordered(order);
    let enabled: Vec<_> = targets.iter().copied().filter(|t| !disabled.iter().any(|d| d == t.id)).collect();
    if enabled.is_empty() {
        targets
    } else {
        enabled
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Available,
    Unavailable,
    Restricted,
    DisallowedIsp,
    Blocked,
    UnsupportedRegion,
    OriginalsOnly,
    ComingSoon,
    Timeout,
    Failed,
    /// Not upstream's: an external controller cannot run the core's checks.
    NeedsCore,
}

impl Status {
    /// An unknown status reads as a failure.
    pub fn by_id(id: &str) -> Self {
        match id {
            "available" => Self::Available,
            "unavailable" => Self::Unavailable,
            "restricted" => Self::Restricted,
            "disallowed-isp" => Self::DisallowedIsp,
            "blocked" => Self::Blocked,
            "unsupported-region" => Self::UnsupportedRegion,
            "originals-only" => Self::OriginalsOnly,
            "coming-soon" => Self::ComingSoon,
            "timeout" => Self::Timeout,
            _ => Self::Failed,
        }
    }
    /// _statusLabel, as source texts for the catalogs.
    pub fn label(self) -> &'static str {
        match self {
            Self::Available => "可用",
            Self::Unavailable => "不可用",
            Self::Restricted => "访问受限",
            Self::DisallowedIsp => "不允许的 ISP",
            Self::Blocked => "已被封禁",
            Self::UnsupportedRegion => "地区不支持",
            Self::OriginalsOnly => "仅限自制内容",
            Self::ComingSoon => "即将上线",
            Self::Timeout => "超时",
            Self::Failed => "检测失败",
            Self::NeedsCore => "需要内置内核",
        }
    }
    /// _statusColor: 1 success, 2 warning, 3 error.
    pub fn tone(self) -> i32 {
        match self {
            Self::Available => 1,
            Self::Unavailable | Self::Timeout | Self::Failed => 3,
            _ => 2,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub status: Status,
    pub delay: u64,
    pub node: String,
    pub region: String,
    /// The address the service itself saw, which a node that routes the
    /// service out another way does not share with its other traffic.
    pub ip: String,
}

impl Check {
    pub fn failed(check: &Self) -> bool {
        matches!(check.status, Status::Timeout | Status::Failed)
    }
    pub fn plain(status: Status, delay: u64) -> Self {
        Self { status, delay, node: String::new(), region: String::new(), ip: String::new() }
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or("").into()
}
fn hits(value: &Value) -> Vec<Hit> {
    serde_json::from_value(value.clone()).unwrap_or_default()
}
fn first_chain(value: &Value) -> String {
    value.get(0).map(text).unwrap_or_default()
}

pub fn check_arguments(target: &str, proxied: bool) -> Value {
    json!({"proxy-name": if proxied { ROUTED } else { DIRECT }, "names": [target], "timeout": TIMEOUT})
}

/// ServiceCheck.of, from the reply to `probe.services`.
pub fn check_answer(target: &str, reply: &Value) -> Option<Answer<Check>> {
    let item = reply.as_array()?.iter().find(|i| i["name"] == target)?;
    let check = Check {
        status: Status::by_id(item["status"].as_str().unwrap_or("")),
        delay: item["delay"].as_i64().filter(|d| *d > 0).unwrap_or(0) as u64,
        node: first_chain(&item["chains"]),
        region: text(&item["region"]),
        ip: text(&item["ip"]),
    };
    Some(Answer {
        timed_out: check.status == Status::Timeout,
        value: Some(check),
        core_epoch: item["core-epoch"].as_u64(),
        version: item["route-version"].as_u64(),
        hits: hits(&item["hits"]),
        ..Answer::default()
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IpInfo {
    pub ip: String,
    pub country: String,
}

/// ipInfoSources, in the order they are raced.
pub const IP_SOURCES: [&str; 8] = [
    "https://www.cloudflare.com/cdn-cgi/trace",
    "https://api.ip.sb/geoip",
    "https://ipinfo.io/json",
    "https://ipwho.is",
    "https://get.geojs.io/v1/ip/geo.json",
    "https://api.country.is",
    "https://api.ipquery.io/?format=json",
    "https://ident.me/json",
];

/// REUSE is the route token of the answer kept for this proxy (Concord 75f4014
/// OutboundIpParams.reuse); a core that cannot tell leaves it unanswered.
pub fn ip_arguments(proxy: &str, reuse: Option<&str>) -> Value {
    let mut arguments = json!({"proxy-name": proxy, "urls": IP_SOURCES, "timeout": IP_TIMEOUT});
    if let Some(reuse) = reuse {
        arguments["reuse"] = json!(reuse);
    }
    arguments
}

/// IpInfo's per-source parsers.
pub fn parse_ip(url: &str, body: &str) -> Option<IpInfo> {
    let info = |ip: &str, country: &str| Some(IpInfo { ip: ip.into(), country: country.into() });
    if url.ends_with("/cdn-cgi/trace") {
        let field = |key: &str| body.lines().filter_map(|l| l.split_once('=')).filter(|(k, _)| *k == key).map(|(_, v)| v).next_back();
        return info(field("ip")?, field("loc")?);
    }
    let json: Value = serde_json::from_str(body).ok()?;
    let country = match url {
        "https://ipinfo.io/json" | "https://api.country.is" => &json["country"],
        "https://ident.me/json" => &json["cc"],
        "https://api.ipquery.io/?format=json" => &json["location"]["country_code"],
        _ => &json["country_code"],
    };
    info(json["ip"].as_str()?, country.as_str()?)
}

/// OutboundIpProbe.probe: a node leaves through the same address whatever it
/// is asked for, so its own answer comes along.
pub fn ip_answers(target: &str, reply: &Value) -> std::collections::HashMap<String, Answer<IpInfo>> {
    let error = reply["error"].as_str().unwrap_or("");
    let value = if error.is_empty() {
        parse_ip(reply["url"].as_str().unwrap_or(""), reply["body"].as_str().unwrap_or(""))
    } else {
        None
    };
    let answer = |value: Option<IpInfo>, hits: Vec<Hit>| Answer {
        value,
        core_epoch: reply["core-epoch"].as_u64(),
        version: reply["route-version"].as_u64(),
        hits,
        timed_out: error == "timeout",
        route: reply["route"].as_str().map(String::from),
        reused: reply["reused"].as_bool().unwrap_or(false),
    };
    let exit = first_chain(&reply["chains"]);
    let mut answers = std::collections::HashMap::from([(target.to_string(), answer(value.clone(), hits(&reply["hits"])))]);
    if value.is_some() && !exit.is_empty() && exit != target {
        answers.insert(exit, answer(value, hits(&reply["node-hits"])));
    }
    answers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_drops_unknown_and_repeated_ids_and_appends_the_missing() {
        let ids = |t: Vec<&Target>| t.iter().map(|t| t.id).collect::<Vec<_>>();
        assert_eq!(ids(ordered(&[])), TARGETS.iter().map(|t| t.id).collect::<Vec<_>>());
        let order = ["netflix", "retired", "google", "netflix"].map(String::from);
        let ordered = ids(ordered(&order));
        assert_eq!(&ordered[..3], ["netflix", "google", "github"]);
        assert_eq!(ordered.len(), TARGETS.len());
        let disabled = ["google".to_string()];
        assert_eq!(ids(enabled(&order, &disabled))[..2], ["netflix", "github"]);
        let all: Vec<_> = TARGETS.iter().map(|t| t.id.to_string()).collect();
        assert_eq!(enabled(&[], &all).len(), TARGETS.len());
    }

    #[test]
    fn reads_a_service_check_and_its_placeholders() {
        let reply = json!([{"name":"netflix","status":"originals-only","region":"JP","ip":"198.51.100.9","delay":87,
            "chains":["JP-02","auto"],"checked-at":1,"core-epoch":7,"route-version":42,
            "hits":[{"host":"www.netflix.com:443","exit":"JP-02"}]}]);
        let answer = check_answer("netflix", &reply).unwrap();
        assert_eq!((answer.core_epoch, answer.version, answer.hits[0].exit.as_str()), (Some(7), Some(42), "JP-02"));
        let check = answer.value.unwrap();
        assert_eq!((check.status, check.delay, check.node.as_str()), (Status::OriginalsOnly, 87, "JP-02"));
        assert!(!Check::failed(&check));
        let failed = check_answer("google", &json!([{"name":"google","status":"brand-new"}])).unwrap().value.unwrap();
        assert_eq!((failed.status, failed.delay), (Status::Failed, 0));
        assert!(check_answer("google", &reply).is_none());
    }

    #[test]
    fn reads_the_address_from_every_source() {
        let bodies = [
            "fl=1\nip=203.0.113.9\nloc=JP\n",
            r#"{"ip":"203.0.113.9","country_code":"JP"}"#,
            r#"{"ip":"203.0.113.9","country":"JP"}"#,
            r#"{"ip":"203.0.113.9","country_code":"JP"}"#,
            r#"{"ip":"203.0.113.9","country_code":"JP"}"#,
            r#"{"ip":"203.0.113.9","country":"JP"}"#,
            r#"{"ip":"203.0.113.9","location":{"country_code":"JP"}}"#,
            r#"{"ip":"203.0.113.9","cc":"JP"}"#,
        ];
        for (url, body) in IP_SOURCES.iter().zip(bodies) {
            assert_eq!(parse_ip(url, body), Some(IpInfo { ip: "203.0.113.9".into(), country: "JP".into() }), "{url}");
            assert_eq!(parse_ip(url, "<html>"), None);
        }
    }

    #[test]
    fn the_exit_node_shares_the_routed_answer() {
        let reply = json!({"url":IP_SOURCES[5],"body":r#"{"ip":"203.0.113.9","country":"JP"}"#,"chains":["JP-02","auto"],
            "core-epoch":1,"route-version":2,"hits":[{"host":"a","exit":"x"}],"node-hits":[{"host":"a","proxy":"JP-02","exit":"x"}]});
        let answers = ip_answers(ROUTED, &reply);
        assert_eq!(answers["JP-02"].value, answers[""].value);
        assert_eq!(answers["JP-02"].hits[0].proxy, "JP-02");
        let timeout = ip_answers(ROUTED, &json!({"url":"","body":"","error":"timeout","core-epoch":1,"route-version":2}));
        assert!(timeout[""].timed_out && timeout.len() == 1);
    }
}
