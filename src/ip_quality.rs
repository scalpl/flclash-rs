//! common/ip_quality.dart: what kind of network an address belongs to and how
//! clean it looks, merged from several free lookups asked in two waves.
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

/// _scoring and _fallbacks: every scoring source is asked and waited for, so
/// an address scores the same whichever of them is fastest; the others only
/// while the type is still unknown. [organization] and [asn] merge in order.
const WAVES: [&[Source]; 2] = [&[Source::IpLocate, Source::IpQuery, Source::ProxyCheck], &[Source::IdentMe, Source::IpApiCom, Source::IpApiIs]];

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

/// IpFlag of models/ip_quality.dart, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Flag {
    Vpn,
    Proxy,
    Tor,
    Abuser,
}

impl Flag {
    pub const ALL: [Flag; 4] = [Flag::Vpn, Flag::Proxy, Flag::Tor, Flag::Abuser];
    pub fn label(self) -> &'static str {
        match self {
            Self::Vpn => "VPN",
            Self::Proxy => "代理",
            Self::Tor => "Tor",
            Self::Abuser => "滥用记录",
        }
    }
}

/// IpSourceReport: what one source says about an address. A None flag is one
/// that source does not report, which is not the same as reporting it clear.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub source: Source,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vpn: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tor: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub abuser: Option<bool>,
}

impl Report {
    fn new(source: Source) -> Self {
        Self { source, vpn: None, proxy: None, tor: None, abuser: None }
    }
    fn of(&self, flag: Flag) -> Option<bool> {
        match flag {
            Flag::Vpn => self.vpn,
            Flag::Proxy => self.proxy,
            Flag::Tor => self.tor,
            Flag::Abuser => self.abuser,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpQuality {
    pub ip: String,
    #[serde(rename = "type")]
    pub kind: Kind,
    pub reports: Vec<Report>,
    #[serde(default)]
    pub organization: Option<String>,
    #[serde(default)]
    pub asn: Option<u64>,
}

/// ipScoreGood and ipScoreNormal.
pub const SCORE_GOOD: u32 = 80;
pub const SCORE_NORMAL: u32 = 50;

impl IpQuality {
    /// tallyOf: how many sources flag it, of those that report the flag.
    pub fn tally(&self, flag: Flag) -> (u32, u32) {
        let answers: Vec<bool> = self.reports.iter().filter_map(|r| r.of(flag)).collect();
        (answers.iter().filter(|hit| **hit).count() as u32, answers.len() as u32)
    }
    /// deductions: the type's points (flag None), then each flag's.
    pub fn deductions(&self) -> Vec<(Option<Flag>, u32)> {
        let type_points = match self.kind {
            Kind::Residential | Kind::Mobile => 0,
            Kind::Business => 10,
            Kind::Hosting => 25,
        };
        let mut list = Vec::new();
        if type_points > 0 {
            list.push((None, type_points));
        }
        for flag in Flag::ALL {
            let (hits, reporters) = self.tally(flag);
            if hits > 0 {
                let share = |weight: f64| (weight * hits as f64 / reporters as f64).round() as u32;
                let points = match flag {
                    Flag::Vpn => share(15.0),
                    Flag::Proxy => share(20.0),
                    Flag::Tor => 70,
                    Flag::Abuser => 55,
                };
                list.push((Some(flag), points));
            }
        }
        list
    }
    /// 100 is cleanest. None unless some source reports VPN, proxy and Tor, as
    /// an address nobody checked would otherwise score as a clean one.
    pub fn score(&self) -> Option<u32> {
        let checked = self.reports.iter().any(|r| r.vpn.is_some() && r.proxy.is_some() && r.tor.is_some());
        checked.then(|| 100u32.saturating_sub(self.deductions().iter().map(|(_, p)| p).sum()))
    }
    /// IpQualityLevel: 1 good, 2 normal, 3 risky; 0 with no score.
    pub fn level(&self) -> i32 {
        match self.score() {
            None => 0,
            Some(s) if s >= SCORE_GOOD => 1,
            Some(s) if s >= SCORE_NORMAL => 2,
            Some(_) => 3,
        }
    }
    pub fn level_label(&self) -> &'static str {
        ["", "优", "普通", "风险"][self.level() as usize]
    }
    pub fn sources(&self) -> String {
        self.reports.iter().map(|r| r.source.label()).collect::<Vec<_>>().join(" · ")
    }
}

/// _Answer: one source's report, the type it states, and whether its silence
/// on hosting and mobile stands for residential.
#[derive(Clone, Debug)]
struct Answer {
    report: Report,
    kind: Option<Kind>,
    assumes_residential: bool,
    organization: Option<String>,
    asn: Option<u64>,
}

type Parsed = Result<Answer, Failure>;

fn flag(value: &Value) -> bool {
    value == &Value::Bool(true)
}
fn reported(value: &Value) -> Option<bool> {
    value.as_bool()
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
fn required(value: &Value) -> Result<&Value, Failure> {
    if value.is_object() { Ok(value) } else { Err(Failure::Failed) }
}

/// _answer: an answer that says nothing about the address is NoType.
fn answer(report: Report, kind: Option<Kind>, assumes_residential: bool, organization: Option<String>, asn: Option<u64>) -> Parsed {
    let silent = kind.is_none() && !assumes_residential && report == Report::new(report.source);
    if silent {
        return Err(Failure::NoType);
    }
    Ok(Answer { report, kind, assumes_residential, organization, asn })
}

fn parse(source: Source, ip: &str, json: &Value) -> Parsed {
    let report = |vpn: &Value, proxy: &Value, tor: &Value, abuser: &Value| Report {
        source,
        vpn: reported(vpn),
        proxy: reported(proxy),
        tor: reported(tor),
        abuser: reported(abuser),
    };
    match source {
        Source::IdentMe => {
            if json["ip"] != ip {
                return Err(Failure::IpMismatch);
            }
            answer(Report::new(source), declared(&json["type"]), false, text(&json["aso"]), asn(&json["asn"]))
        }
        Source::IpApiCom => {
            if json["status"] != "success" {
                return Err(Failure::Failed);
            }
            answer(
                Report { proxy: reported(&json["proxy"]), ..Report::new(source) },
                pick(flag(&json["hosting"]), flag(&json["mobile"]), None),
                true,
                text(&json["org"]).or_else(|| text(&json["isp"])),
                asn(&json["as"]),
            )
        }
        Source::IpQuery => {
            let (risk, isp) = (required(&json["risk"])?, &json["isp"]);
            answer(
                report(&risk["is_vpn"], &risk["is_proxy"], &risk["is_tor"], &Value::Null),
                pick(flag(&risk["is_datacenter"]), flag(&risk["is_mobile"]), None),
                true,
                text(&isp["org"]).or_else(|| text(&isp["isp"])),
                asn(&isp["asn"]),
            )
        }
        Source::IpLocate => {
            let (privacy, company, network) = (&json["privacy"], &json["company"], &json["asn"]);
            answer(
                report(&privacy["is_vpn"], &privacy["is_proxy"], &privacy["is_tor"], &privacy["is_abuser"]),
                pick(flag(&privacy["is_hosting"]), false, declared(&company["type"]).or_else(|| declared(&network["type"]))),
                false,
                text(&company["name"]).or_else(|| text(&network["name"])),
                asn(&network["asn"]),
            )
        }
        Source::ProxyCheck => {
            match json["status"].as_str() {
                Some("ok" | "warning") => {}
                Some("denied") => return Err(Failure::RateLimited),
                _ => return Err(Failure::Failed),
            }
            let result = required(&json[ip])?;
            let (network, detections) = (&result["network"], &result["detections"]);
            let stated_kind = match network["type"].as_str() {
                Some("Residential") => Some(Kind::Residential),
                Some("Business") => Some(Kind::Business),
                _ => None,
            };
            let (compromised, scraper) = (reported(&detections["compromised"]), reported(&detections["scraper"]));
            let abuser = if compromised.is_none() && scraper.is_none() { None } else { Some(compromised == Some(true) || scraper == Some(true)) };
            answer(
                Report { abuser, ..report(&detections["vpn"], &detections["proxy"], &detections["tor"], &Value::Null) },
                pick(flag(&detections["hosting"]) || network["type"] == "Hosting", network["type"] == "Wireless", stated_kind),
                false,
                text(&network["organisation"]),
                asn(&network["asn"]),
            )
        }
        Source::IpApiIs => {
            let (company, network) = (&json["company"], &json["asn"]);
            answer(
                report(&json["is_vpn"], &json["is_proxy"], &json["is_tor"], &json["is_abuser"]),
                pick(flag(&json["is_datacenter"]), flag(&json["is_mobile"]), declared(&company["type"]).or_else(|| declared(&network["type"]))),
                false,
                text(&company["name"]).or_else(|| text(&network["org"])),
                asn(&network["asn"]),
            )
        }
    }
}

/// _merge: hosting over mobile over the first stated type, else residential
/// when a source takes silence so; None while nothing determines the type.
fn merge(ip: &str, answers: &[Answer]) -> Option<IpQuality> {
    let stated: Vec<Kind> = answers.iter().filter_map(|a| a.kind).collect();
    let kind = if stated.contains(&Kind::Hosting) {
        Kind::Hosting
    } else if stated.contains(&Kind::Mobile) {
        Kind::Mobile
    } else if let Some(first) = stated.first() {
        *first
    } else if answers.iter().any(|a| a.assumes_residential) {
        Kind::Residential
    } else {
        return None;
    };
    Some(IpQuality {
        ip: ip.into(),
        kind,
        reports: answers.iter().map(|a| a.report.clone()).collect(),
        organization: answers.iter().find_map(|a| a.organization.clone()),
        asn: answers.iter().find_map(|a| a.asn),
    })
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
    lookup_within(fetch, ip, TIMEOUT + Duration::from_secs(1))
}

fn lookup_within(fetch: Fetch, ip: &str, timeout: Duration) -> Result<IpQuality, Vec<(Source, Failure)>> {
    let mut answers = Vec::new();
    let mut failures = Vec::new();
    for wave in WAVES {
        let replies: Vec<_> = wave
            .iter()
            .map(|source| {
                let (fetch, ip, source) = (fetch.clone(), ip.to_string(), *source);
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(query(&fetch, source, &ip));
                });
                (source, rx)
            })
            .collect();
        // Future.wait keeps the wave's order, whichever answers first.
        let deadline = Instant::now() + timeout;
        for (source, rx) in replies {
            match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).unwrap_or(Err(Failure::Timeout)) {
                Ok(answer) => answers.push(answer),
                Err(failure) => failures.push((source, failure)),
            }
        }
        if let Some(quality) = merge(ip, &answers) {
            return Ok(quality);
        }
    }
    failures.sort_by_key(|(source, _)| *source);
    Err(failures)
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
    fn run(replies: Vec<(&'static str, Reply)>, timeout: u64) -> (Result<IpQuality, Vec<(Source, Failure)>>, Vec<String>) {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        let fetch: Fetch = Arc::new(move |url| {
            seen.lock().unwrap().push(url.to_string());
            let (status, body, delay) = replies.iter().find(|(h, _)| url.contains(&format!("//{h}/"))).map(|(_, r)| r.clone()).unwrap_or((503, Value::Null, 0));
            std::thread::sleep(Duration::from_millis(delay));
            Ok((status, body.to_string()))
        });
        let result = lookup_within(fetch, IP, Duration::from_millis(timeout));
        let asked = asked.lock().unwrap().clone();
        (result, asked)
    }
    fn ok(body: Value) -> Reply {
        (200, body, 0)
    }
    fn report(source: Source, flags: [Option<bool>; 4]) -> Report {
        let [vpn, proxy, tor, abuser] = flags;
        Report { source, vpn, proxy, tor, abuser }
    }
    fn quality(kind: Kind, report: Report, organization: &str, asn: u64) -> IpQuality {
        IpQuality { ip: IP.into(), kind, reports: vec![report], organization: Some(organization.into()), asn: Some(asn) }
    }
    const N: Option<bool> = None;
    const F: Option<bool> = Some(false);
    const T: Option<bool> = Some(true);

    #[test]
    fn reads_the_type_and_flags_from_each_source() {
        // The samples of upstream v0.9.6 ip_quality_test.dart.
        let samples = [
            ("ident.me", json!({"ip":IP,"aso":"Example Broadband","asn":64500,"type":"isp","cc":"GB"}), quality(Kind::Residential, report(Source::IdentMe, [N; 4]), "Example Broadband", 64500)),
            ("ip-api.com", json!({"status":"success","isp":"Example Hosting","org":"Example Cloud","as":"AS64501 Example Hosting","mobile":false,"proxy":true,"hosting":true}),
                quality(Kind::Hosting, report(Source::IpApiCom, [N, T, N, N]), "Example Cloud", 64501)),
            ("api.ipquery.io", json!({"ip":IP,"isp":{"asn":"AS64502","org":"Example Mobile","isp":"Example"},"risk":{"is_mobile":true,"is_vpn":false,"is_tor":true,"is_proxy":false,"is_datacenter":false,"risk_score":0}}),
                quality(Kind::Mobile, report(Source::IpQuery, [F, F, T, N]), "Example Mobile", 64502)),
            ("iplocate.io", json!({"ip":IP,"asn":{"asn":"AS64503","name":"Example Broadband","type":"isp"},"privacy":{"is_abuser":false,"is_hosting":true,"is_proxy":false,"is_tor":false,"is_vpn":false},"company":{"name":"Example Leasing","type":"hosting"}}),
                quality(Kind::Hosting, report(Source::IpLocate, [F, F, F, F]), "Example Leasing", 64503)),
            ("proxycheck.io", json!({"status":"ok",IP:{"network":{"asn":"AS64504","organisation":"Example Business","type":"Business"},"detections":{"proxy":false,"vpn":true,"tor":false,"hosting":false,"compromised":false,"scraper":true,"risk":0}}}),
                quality(Kind::Business, report(Source::ProxyCheck, [T, F, F, T]), "Example Business", 64504)),
            ("api.ipapi.is", json!({"ip":IP,"is_datacenter":true,"is_mobile":false,"is_vpn":false,"is_proxy":false,"is_tor":true,"is_abuser":true,"company":{"name":"VPS ACE","type":"business"},"asn":{"asn":36352,"org":"HostPapa","type":"hosting"}}),
                quality(Kind::Hosting, report(Source::IpApiIs, [F, F, T, T]), "VPS ACE", 36352)),
        ];
        for (host, body, expected) in samples {
            assert_eq!(run(vec![(host, ok(body))], 1000).0, Ok(expected), "{host}");
        }
    }

    #[test]
    fn waits_for_every_scoring_source_and_merges_what_they_say() {
        let (result, asked) = run(
            vec![
                ("api.ipquery.io", ok(json!({"isp":{"org":"Example Query","asn":"AS64510"},"risk":{"is_datacenter":false,"is_vpn":true}}))),
                ("iplocate.io", (200, json!({"company":{"name":"Example Leasing","type":"business"},"privacy":{"is_vpn":false}}), 40)),
                ("proxycheck.io", ok(json!({"status":"ok",IP:{"detections":{"hosting":true}}}))),
            ],
            1000,
        );
        let quality = result.unwrap();
        assert_eq!(quality.kind, Kind::Hosting);
        assert_eq!(quality.organization.as_deref(), Some("Example Leasing"));
        assert_eq!(quality.asn, Some(64510));
        assert_eq!(quality.reports.iter().map(|r| r.source).collect::<Vec<_>>(), [Source::IpLocate, Source::IpQuery, Source::ProxyCheck]);
        assert_eq!(quality.tally(Flag::Vpn), (1, 2));
        assert_eq!(asked.len(), 3);
    }

    #[test]
    fn asks_the_others_only_while_the_type_is_unknown() {
        let (result, asked) = run(vec![("ident.me", ok(json!({"ip":IP,"type":"business"})))], 1000);
        let quality = result.unwrap();
        assert_eq!((quality.kind, quality.score(), quality.level()), (Kind::Business, None, 0));
        assert_eq!(asked.len(), 6);
        let (result, _) = run(vec![("api.ipquery.io", ok(json!({"risk":{"is_datacenter":false,"is_mobile":false}})))], 1000);
        assert_eq!(result.unwrap().kind, Kind::Residential);
    }

    #[test]
    fn lists_why_each_source_failed() {
        let (result, asked) = run(
            vec![
                ("ident.me", ok(json!({"ip":"198.51.100.1","type":"isp"}))),
                ("ip-api.com", ok(json!({"status":"fail","message":"private range"}))),
                ("api.ipquery.io", (429, Value::Null, 0)),
                ("iplocate.io", ok(json!({"company":{"name":"Example Leasing"}}))),
                ("proxycheck.io", ok(json!({"status":"denied","message":"limit reached"}))),
                ("api.ipapi.is", (200, json!({"is_datacenter":true}), 300)),
            ],
            100,
        );
        assert_eq!(
            result.unwrap_err(),
            vec![
                (Source::IdentMe, Failure::IpMismatch),
                (Source::IpApiCom, Failure::Failed),
                (Source::IpQuery, Failure::RateLimited),
                (Source::IpLocate, Failure::NoType),
                (Source::ProxyCheck, Failure::RateLimited),
                (Source::IpApiIs, Failure::Timeout),
            ]
        );
        assert_eq!(asked.len(), 6);
    }

    #[test]
    fn scores_as_upstream() {
        // models/ip_quality.dart: deductions, score and level.
        let clean = quality(Kind::Residential, report(Source::IpLocate, [F, F, F, F]), "A", 1);
        assert_eq!((clean.score(), clean.level(), clean.level_label()), (Some(100), 1, "优"));
        assert!(clean.deductions().is_empty());
        let mut hosting = quality(Kind::Hosting, report(Source::IpLocate, [T, F, F, N]), "A", 1);
        hosting.reports.push(report(Source::IpQuery, [F, T, F, N]));
        // 25 for the type, 15 × 1/2 rounds to 8, 20 × 1/2 to 10.
        assert_eq!(hosting.deductions(), vec![(None, 25), (Some(Flag::Vpn), 8), (Some(Flag::Proxy), 10)]);
        assert_eq!((hosting.score(), hosting.level()), (Some(57), 2));
        let tor = quality(Kind::Business, report(Source::IpQuery, [F, F, T, N]), "A", 1);
        assert_eq!((tor.score(), tor.level(), tor.level_label()), (Some(20), 3, "风险"));
        let worst = quality(Kind::Hosting, report(Source::IpApiIs, [T, T, T, T]), "A", 1);
        assert_eq!(worst.score(), Some(0));
        let unchecked = quality(Kind::Residential, report(Source::IpApiCom, [N, F, N, N]), "A", 1);
        assert_eq!((unchecked.score(), unchecked.level_label()), (None, ""));
        assert_eq!(unchecked.tally(Flag::Tor), (0, 0));
    }

    #[test]
    fn records_last_three_days() {
        let dir = std::env::temp_dir().join(format!("flclash-ip-quality-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A record kept by v0.9.5 is dropped rather than read as clean.
        std::fs::write(dir.join("ip-quality.json"), br#"{"203.0.113.9":{"quality":{"ip":"203.0.113.9","source":"identMe","type":"hosting"},"checkedAt":1000}}"#).unwrap();
        assert_eq!(Records::load(&dir).fresh(IP, 1000), None);
        let quality = quality(Kind::Hosting, report(Source::IdentMe, [N; 4]), "A", 1);
        Records::load(&dir).put(quality.clone(), 1000);
        let records = Records::load(&dir);
        assert_eq!(records.fresh(IP, 1000 + MAX_AGE - 1), Some(quality));
        assert_eq!(records.fresh(IP, 1000 + MAX_AGE), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
