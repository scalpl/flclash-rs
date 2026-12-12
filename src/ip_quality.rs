//! common/ip_quality.dart: what kind of network an address belongs to, asked
//! of several free lookups in waves, the first one that states a type winning.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};

/// ipQualityMaxAge and ipQualityFailureCooldown of providers/ip_quality.dart.
const MAX_AGE: u64 = 3 * 24 * 3600;
pub const COOLDOWN: Duration = Duration::from_secs(5 * 60);
const TIMEOUT: Duration = Duration::from_secs(8);
const HEDGE: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    IdentMe,
    IpApiCom,
    IpQuery,
    IpLocate,
    ProxyCheck,
    IpApiIs,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Self::IdentMe => "ident.me",
            Self::IpApiCom => "ip-api.com",
            Self::IpQuery => "ipquery.io",
            Self::IpLocate => "iplocate.io",
            Self::ProxyCheck => "proxycheck.io",
            Self::IpApiIs => "ipapi.is",
        }
    }
    fn url(self, ip: &str) -> String {
        match self {
            Self::IdentMe => "https://ident.me/json".into(),
            // ip-api.com serves HTTPS only on its paid plan.
            Self::IpApiCom => format!("http://ip-api.com/json/{ip}?fields=status,isp,org,as,mobile,proxy,hosting"),
            Self::IpQuery => format!("https://api.ipquery.io/{ip}?format=json"),
            Self::IpLocate => format!("https://iplocate.io/api/lookup/{ip}"),
            Self::ProxyCheck => format!("https://proxycheck.io/v3/{ip}"),
            Self::IpApiIs => format!("https://api.ipapi.is/?q={ip}"),
        }
    }
}

/// A later wave only starts while the earlier ones are still unanswered, so
/// the sources with the tightest free quotas are asked last and rarely.
const WAVES: [&[Source]; 4] = [
    &[Source::IdentMe, Source::IpApiCom, Source::IpQuery],
    &[Source::IpLocate],
    &[Source::IpApiIs],
    &[Source::ProxyCheck],
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    NoType,
    Timeout,
    RateLimited,
    Failed,
    IpMismatch,
}

impl Failure {
    pub fn label(self) -> &'static str {
        match self {
            Self::NoType => "无法判定类型",
            Self::Timeout => "超时",
            Self::RateLimited => "限流",
            Self::Failed => "检测失败",
            Self::IpMismatch => "出站 IP 不一致",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Residential,
    Mobile,
    Business,
    Hosting,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Residential => "住宅",
            Self::Mobile => "移动网络",
            Self::Business => "商业",
            Self::Hosting => "机房",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpQuality {
    pub ip: String,
    pub source: Source,
    #[serde(rename = "type")]
    pub kind: Kind,
    #[serde(default)]
    pub organization: Option<String>,
    #[serde(default)]
    pub asn: Option<u64>,
    #[serde(default)]
    pub is_proxy: bool,
    #[serde(default)]
    pub is_vpn: bool,
    #[serde(default)]
    pub is_tor: bool,
    #[serde(default)]
    pub is_abuser: bool,
}

impl IpQuality {
    /// IpQualityLevel: 1 good, 2 normal, 3 risky.
    pub fn level(&self) -> i32 {
        if self.is_tor || self.is_abuser {
            3
        } else if self.kind == Kind::Hosting {
            2
        } else {
            1
        }
    }
    pub fn level_label(&self) -> &'static str {
        ["优", "普通", "风险"][self.level() as usize - 1]
    }
    pub fn flags(&self) -> Vec<&'static str> {
        [(self.is_tor, "Tor"), (self.is_abuser, "滥用记录"), (self.is_vpn, "VPN"), (self.is_proxy, "代理")]
            .into_iter()
            .filter(|(on, _)| *on)
            .map(|(_, label)| label)
            .collect()
    }
}

/// An inferred type is the source's silence about hosting and mobile taken as
/// residential; it only stands in when no source states a type.
type Parsed = Result<(IpQuality, bool), Failure>;

fn flag(value: &Value) -> bool {
    value == &Value::Bool(true)
}
fn text(value: &Value) -> Option<String> {
    value.as_str().filter(|t| !t.is_empty()).map(Into::into)
}
fn asn(value: &Value) -> Option<u64> {
    let number = value.as_u64().or_else(|| {
        let text = value.as_str()?;
        let digits: String = text.chars().skip_while(|c| !c.is_ascii_digit()).take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    });
    number.filter(|n| *n != 0)
}
fn declared(value: &Value) -> Option<Kind> {
    match value.as_str()? {
        "isp" => Some(Kind::Residential),
        "business" | "education" | "government" | "banking" => Some(Kind::Business),
        "hosting" => Some(Kind::Hosting),
        _ => None,
    }
}
fn pick(hosting: bool, mobile: bool, declared: Option<Kind>) -> Option<Kind> {
    if hosting || declared == Some(Kind::Hosting) {
        Some(Kind::Hosting)
    } else if mobile {
        Some(Kind::Mobile)
    } else {
        declared
    }
}

fn parse(source: Source, ip: &str, json: &Value) -> Parsed {
    let build = |kind: Option<Kind>, organization: Option<String>, number: Option<u64>, flags: [bool; 4]| {
        let [is_proxy, is_vpn, is_tor, is_abuser] = flags;
        let kind = kind.ok_or(Failure::NoType)?;
        Ok(IpQuality { ip: ip.into(), source, kind, organization, asn: number, is_proxy, is_vpn, is_tor, is_abuser })
    };
    let stated = |quality: Result<IpQuality, Failure>| quality.map(|q| (q, false));
    match source {
        Source::IdentMe => {
            if json["ip"] != ip {
                return Err(Failure::IpMismatch);
            }
            stated(build(declared(&json["type"]), text(&json["aso"]), asn(&json["asn"]), [false; 4]))
        }
        Source::IpApiCom => {
            if json["status"] != "success" {
                return Err(Failure::Failed);
            }
            let kind = pick(flag(&json["hosting"]), flag(&json["mobile"]), None);
            build(
                kind.or(Some(Kind::Residential)),
                text(&json["org"]).or_else(|| text(&json["isp"])),
                asn(&json["as"]),
                [flag(&json["proxy"]), false, false, false],
            )
            .map(|q| (q, kind.is_none()))
        }
        Source::IpQuery => {
            let (risk, isp) = (&json["risk"], &json["isp"]);
            let kind = pick(flag(&risk["is_datacenter"]), flag(&risk["is_mobile"]), None);
            build(
                kind.or(Some(Kind::Residential)),
                text(&isp["org"]).or_else(|| text(&isp["isp"])),
                asn(&isp["asn"]),
                [flag(&risk["is_proxy"]), flag(&risk["is_vpn"]), flag(&risk["is_tor"]), false],
            )
            .map(|q| (q, kind.is_none()))
        }
        Source::IpLocate => {
            let (privacy, company, network) = (&json["privacy"], &json["company"], &json["asn"]);
            stated(build(
                pick(flag(&privacy["is_hosting"]), false, declared(&company["type"]).or_else(|| declared(&network["type"]))),
                text(&company["name"]).or_else(|| text(&network["name"])),
                asn(&network["asn"]),
                [flag(&privacy["is_proxy"]), flag(&privacy["is_vpn"]), flag(&privacy["is_tor"]), flag(&privacy["is_abuser"])],
            ))
        }
        Source::ProxyCheck => {
            match json["status"].as_str() {
                Some("ok" | "warning") => {}
                Some("denied") => return Err(Failure::RateLimited),
                _ => return Err(Failure::Failed),
            }
            let (network, detections) = (&json[ip]["network"], &json[ip]["detections"]);
            let stated_kind = match network["type"].as_str() {
                Some("Residential") => Some(Kind::Residential),
                Some("Business") => Some(Kind::Business),
                _ => None,
            };
            stated(build(
                pick(flag(&detections["hosting"]) || network["type"] == "Hosting", network["type"] == "Wireless", stated_kind),
                text(&network["organisation"]),
                asn(&network["asn"]),
                [flag(&detections["proxy"]), flag(&detections["vpn"]), flag(&detections["tor"]), false],
            ))
        }
        Source::IpApiIs => {
            let (company, network) = (&json["company"], &json["asn"]);
            stated(build(
                pick(
                    flag(&json["is_datacenter"]),
                    flag(&json["is_mobile"]),
                    declared(&company["type"]).or_else(|| declared(&network["type"])),
                ),
                text(&company["name"]).or_else(|| text(&network["org"])),
                asn(&network["asn"]),
                [flag(&json["is_proxy"]), flag(&json["is_vpn"]), flag(&json["is_tor"]), flag(&json["is_abuser"])],
            ))
        }
    }
}

/// The status and body of one GET, or why there was none.
pub type Fetch = Arc<dyn Fn(&str) -> Result<(u16, String), Failure> + Send + Sync>;

pub fn fetcher(client: reqwest::blocking::Client) -> Fetch {
    Arc::new(move |url| {
        use std::io::Read;
        let error = |e: &reqwest::Error| if e.is_timeout() { Failure::Timeout } else { Failure::Failed };
        let response = client.get(url).timeout(TIMEOUT).send().map_err(|e| error(&e))?;
        let status = response.status().as_u16();
        let mut body = String::new();
        response.take(256 * 1024).read_to_string(&mut body).map_err(|_| Failure::Failed)?;
        Ok((status, body))
    })
}

fn query(fetch: &Fetch, source: Source, ip: &str) -> Parsed {
    let (status, body) = fetch(&source.url(ip))?;
    match status {
        429 => return Err(Failure::RateLimited),
        200 => {}
        _ => return Err(Failure::Failed),
    }
    let json = serde_json::from_str::<Value>(&body).ok().filter(Value::is_object).ok_or(Failure::Failed)?;
    parse(source, ip, &json)
}

pub fn lookup(fetch: Fetch, ip: &str) -> Result<IpQuality, Vec<(Source, Failure)>> {
    lookup_within(fetch, ip, HEDGE)
}

fn lookup_within(fetch: Fetch, ip: &str, hedge: Duration) -> Result<IpQuality, Vec<(Source, Failure)>> {
    let (tx, rx) = mpsc::channel::<(Source, Parsed)>();
    let mut waves = WAVES.iter();
    let mut in_flight = 0;
    let mut failures = Vec::new();
    let mut fallback = None;
    let mut next = Instant::now();
    let mut more = true;
    loop {
        if more && (in_flight == 0 || Instant::now() >= next) {
            match waves.next() {
                Some(sources) => {
                    for source in *sources {
                        let (tx, fetch, ip, source) = (tx.clone(), fetch.clone(), ip.to_string(), *source);
                        in_flight += 1;
                        std::thread::spawn(move || {
                            let _ = tx.send((source, query(&fetch, source, &ip)));
                        });
                    }
                    next = Instant::now() + hedge;
                }
                None => more = false,
            }
            continue;
        }
        if in_flight == 0 {
            break;
        }
        let wait = if more { next.saturating_duration_since(Instant::now()) } else { TIMEOUT * 2 };
        match rx.recv_timeout(wait) {
            Ok((source, answer)) => {
                in_flight -= 1;
                match answer {
                    Ok((quality, false)) => return Ok(quality),
                    Ok((quality, true)) => fallback = fallback.or(Some(quality)),
                    Err(failure) => failures.push((source, failure)),
                }
            }
            Err(_) if more => {}
            Err(_) => break,
        }
    }
    fallback.ok_or_else(|| {
        failures.sort_by_key(|(source, _)| *source);
        failures
    })
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    quality: IpQuality,
    checked_at: u64,
}

/// IpQualitiesDao: answers kept for three days, in ip-quality.json.
pub struct Records {
    path: PathBuf,
    records: HashMap<String, Record>,
}

impl Records {
    pub fn load(dir: &std::path::Path) -> Self {
        let path = dir.join("ip-quality.json");
        let records = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { path, records }
    }
    pub fn fresh(&self, ip: &str, now: u64) -> Option<IpQuality> {
        self.records.get(ip).filter(|r| r.checked_at + MAX_AGE > now).map(|r| r.quality.clone())
    }
    pub fn put(&mut self, quality: IpQuality, now: u64) {
        self.records.retain(|_, r| r.checked_at + MAX_AGE > now);
        self.records.insert(quality.ip.clone(), Record { quality, checked_at: now });
        // A cache: losing a write costs one more lookup.
        if let Ok(bytes) = serde_json::to_vec(&self.records) {
            let _ = std::fs::write(&self.path, bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Mutex;

    const IP: &str = "203.0.113.9";

    type Reply = (u16, Value, u64);
    fn run(replies: Vec<(&'static str, Reply)>, hedge: u64) -> (Result<IpQuality, Vec<(Source, Failure)>>, Vec<String>) {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        let fetch: Fetch = Arc::new(move |url| {
            seen.lock().unwrap().push(url.to_string());
            let (status, body, delay) = replies.iter().find(|(h, _)| url.contains(&format!("//{h}/"))).map(|(_, r)| r.clone()).unwrap_or((503, Value::Null, 0));
            std::thread::sleep(Duration::from_millis(delay));
            Ok((status, body.to_string()))
        });
        let result = lookup_within(fetch, IP, Duration::from_millis(hedge));
        let asked = asked.lock().unwrap().clone();
        (result, asked)
    }
    fn quality(source: Source, kind: Kind, organization: &str, asn: u64) -> IpQuality {
        IpQuality { ip: IP.into(), source, kind, organization: Some(organization.into()), asn: Some(asn), is_proxy: false, is_vpn: false, is_tor: false, is_abuser: false }
    }

    #[test]
    fn reads_the_type_and_flags_from_each_source() {
        // The samples of upstream's ip_quality_test.dart.
        let samples = [
            ("ident.me", json!({"ip":IP,"aso":"Example Broadband","asn":64500,"type":"isp","cc":"GB"}), quality(Source::IdentMe, Kind::Residential, "Example Broadband", 64500)),
            ("ip-api.com", json!({"status":"success","isp":"Example Hosting","org":"Example Cloud","as":"AS64501 Example Hosting","mobile":false,"proxy":true,"hosting":true}),
                IpQuality { is_proxy: true, ..quality(Source::IpApiCom, Kind::Hosting, "Example Cloud", 64501) }),
            ("api.ipquery.io", json!({"ip":IP,"isp":{"asn":"AS64502","org":"Example Mobile","isp":"Example"},"risk":{"is_mobile":true,"is_vpn":false,"is_tor":true,"is_proxy":false,"is_datacenter":false}}),
                IpQuality { is_tor: true, ..quality(Source::IpQuery, Kind::Mobile, "Example Mobile", 64502) }),
            ("iplocate.io", json!({"ip":IP,"asn":{"asn":"AS64503","name":"Example Broadband","type":"isp"},"privacy":{"is_hosting":true},"company":{"name":"Example Leasing","type":"hosting"}}),
                quality(Source::IpLocate, Kind::Hosting, "Example Leasing", 64503)),
            ("proxycheck.io", json!({"status":"ok",IP:{"network":{"asn":"AS64504","organisation":"Example Business","type":"Business"},"detections":{"vpn":true}}}),
                IpQuality { is_vpn: true, ..quality(Source::ProxyCheck, Kind::Business, "Example Business", 64504) }),
            ("api.ipapi.is", json!({"ip":IP,"is_datacenter":true,"is_tor":true,"is_abuser":true,"company":{"name":"VPS ACE","type":"business"},"asn":{"asn":36352,"org":"HostPapa","type":"hosting"}}),
                IpQuality { is_tor: true, is_abuser: true, ..quality(Source::IpApiIs, Kind::Hosting, "VPS ACE", 36352) }),
        ];
        for (host, body, expected) in samples {
            assert_eq!(run(vec![(host, (200, body, 0))], 1000).0, Ok(expected), "{host}");
        }
    }

    #[test]
    fn asks_later_waves_only_while_the_earlier_ones_fail() {
        let (result, asked) = run(vec![("iplocate.io", (200, json!({"company":{"type":"hosting"}}), 0))], 1000);
        assert_eq!(result.unwrap().source, Source::IpLocate);
        assert_eq!(asked.len(), 4);
        let (result, asked) = run(
            vec![("ident.me", (200, json!({"ip":IP,"type":"isp"}), 600)), ("iplocate.io", (200, json!({"company":{"type":"business"}}), 10)), ("ip-api.com", (503, Value::Null, 600))],
            50,
        );
        assert_eq!(result.unwrap().kind, Kind::Business);
        assert!(asked.iter().any(|u| u.contains("iplocate")));
    }

    #[test]
    fn an_inferred_type_only_stands_in_when_no_source_states_one() {
        let silent = (200, json!({"status":"success","isp":"Example Broadband","hosting":false,"mobile":false}), 0);
        let (result, asked) = run(vec![("ip-api.com", silent.clone())], 10);
        let quality = result.unwrap();
        assert_eq!((quality.source, quality.kind, quality.level()), (Source::IpApiCom, Kind::Residential, 1));
        assert_eq!(asked.len(), 6);
        let (result, _) = run(vec![("ip-api.com", silent), ("ident.me", (200, json!({"ip":IP,"type":"business"}), 40))], 1000);
        assert_eq!(result.unwrap().source, Source::IdentMe);
    }

    #[test]
    fn reports_why_each_source_failed() {
        let (result, _) = run(
            vec![("ident.me", (200, json!({"ip":"198.51.100.1","type":"isp"}), 0)), ("iplocate.io", (200, json!({}), 0)), ("api.ipapi.is", (429, Value::Null, 0))],
            1000,
        );
        assert_eq!(
            result.unwrap_err(),
            vec![
                (Source::IdentMe, Failure::IpMismatch),
                (Source::IpApiCom, Failure::Failed),
                (Source::IpQuery, Failure::Failed),
                (Source::IpLocate, Failure::NoType),
                (Source::ProxyCheck, Failure::Failed),
                (Source::IpApiIs, Failure::RateLimited),
            ]
        );
    }

    #[test]
    fn records_last_three_days() {
        let dir = std::env::temp_dir().join(format!("flclash-ip-quality-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let quality = quality(Source::IdentMe, Kind::Hosting, "A", 1);
        Records::load(&dir).put(quality.clone(), 1000);
        let records = Records::load(&dir);
        assert_eq!(records.fresh(IP, 1000 + MAX_AGE - 1), Some(quality));
        assert_eq!(records.fresh(IP, 1000 + MAX_AGE), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
