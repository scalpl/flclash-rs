//! Projections for upstream dashboard/widgets/connections_table.dart.
use crate::{FeedRow, RequestRow};
pub fn time(value: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(value)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|_| "—".into())
}
pub fn date(seconds: u64) -> String {
    i64::try_from(seconds)
        .ok()
        .and_then(|s| chrono::DateTime::from_timestamp(s, 0))
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%Y-%m-%d")
                .to_string()
        })
        .unwrap_or_default()
}
/// connections_table.dart _Source: a name the core could not give is "—"
/// beside a "?".
pub fn initial(process: &str) -> String {
    process
        .chars()
        .filter(|c| *c != '—')
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".into())
}
/// GroupMonogram._mark, including an intact first grapheme for emoji-only names.
pub fn monogram(name: &str) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    name.chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_else(|| name.graphemes(true).next().unwrap_or_default().into())
}
pub fn group_summary(
    names: Vec<String>,
    all: &serde_json::Value,
    delays: &crate::delay::State,
) -> Vec<crate::SummaryGroup> {
    names
        .into_iter()
        .map(|name| crate::SummaryGroup {
            now: all[&name]["now"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("—")
                .into(),
            initial: monogram(&name).into(),
            icon: all[&name]["icon"].as_str().unwrap_or("").into(),
            timed_out: delays
                .delay(all, &name, &name, false)
                .0
                .is_some_and(|value| value < 0),
            name: name.into(),
        })
        .collect()
}
pub fn live(connections: &serde_json::Value) -> Vec<FeedRow> {
    let mut rows: Vec<_> = connections["connections"]
        .as_array()
        .into_iter()
        .flatten()
        .collect();
    rows.sort_by(|a, b| b["start"].as_str().cmp(&a["start"].as_str()));
    rows.into_iter()
        .map(|c| {
            let r: RequestRow = crate::requests::from_connection(c, "—", "—");
            FeedRow {
                id: r.id,
                initial: initial(&r.process).into(),
                a: r.process,
                b: r.target,
                c: r.outbound,
                d: r.download,
                e: r.upload,
                protocol: r.network,
                rule: crate::request_view::rule(c).into(),
                duration: crate::request_view::duration(c).into(),
                timestamp: c["start"].as_str().unwrap_or_default().into(),
                download_bytes: c["download"].as_u64().unwrap_or(0).to_string().into(),
                upload_bytes: c["upload"].as_u64().unwrap_or(0).to_string().into(),
                ..Default::default()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn a_connection_without_a_process_reads_as_upstream() {
        assert_eq!(crate::requests::process_name(""), "—");
        assert_eq!((initial("—"), initial("svchost.exe")), ("?".into(), "S".into()));
    }
    #[test]
    fn group_summary_uses_url_scoped_selected_routes_and_unicode_monograms() {
        let all = json!({"A":{"all":["n"],"now":"n","testUrl":"https://a.invalid/"},"B":{"all":["n"],"now":"n","testUrl":"https://b.invalid/"},"Alias":{"all":["A"],"now":"A"},"Empty":{"all":[]},"n":{"type":"Shadowsocks"}});
        let mut delays = crate::delay::State::default();
        let (a, _) = delays.context.resolve(&all, "A", "A");
        let (b, _) = delays.context.resolve(&all, "B", "B");
        delays.values.insert(a, -1);
        delays.values.insert(b, 25);
        let rows = group_summary(
            vec!["A".into(), "B".into(), "Alias".into(), "Empty".into()],
            &all,
            &delays,
        );
        assert!(rows[0].timed_out);
        assert!(!rows[1].timed_out);
        assert!(rows[2].timed_out);
        assert!(!rows[3].timed_out);
        assert_eq!(rows[2].now, "A");
        assert_eq!(rows[3].now, "—");
        assert_eq!(monogram("🙂 tagss"), "T");
        assert_eq!(monogram("🌎 国外媒体"), "国");
        assert_eq!(monogram("👩‍💻"), "👩‍💻");
        assert_eq!(monogram(""), "");
    }
    #[test]
    fn dashboard_uses_newest_connections_and_cumulative_bytes() {
        let data = json!({"connections":[{"id":"old","start":"2026-11-06T01:00:00Z","metadata":{"process":"old.exe"}}, {"id":"new","start":"2026-11-06T02:00:00Z","metadata":{"network":"tcp","processPath":"C:/apps/new.exe","host":"example.invalid","destinationPort":443},"rule":"DomainSuffix","rulePayload":"example.invalid","download":1024,"upload":512,"chains":["DIRECT"]}]});
        let rows = live(&data);
        assert_eq!(rows[0].id, "new");
        assert_eq!(rows[0].a, "new.exe");
        assert_eq!(rows[0].d, crate::api::bytes(1024));
        assert_eq!(rows[0].e, crate::api::bytes(512));
        assert_eq!(rows[0].initial, "N");
        assert_eq!(rows[0].protocol, "TCP");
        assert_eq!(rows[0].rule, "DomainSuffix(example.invalid)");
        assert!(!rows[0].duration.is_empty());
        assert!(!date(1800316800).is_empty());
        assert_eq!(date(u64::MAX), "");
        assert_eq!(time("invalid"), "—");
    }
}
