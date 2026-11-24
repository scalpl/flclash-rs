//! Loon rewrites and JSON edits, from upstream test/common/mitm_module_test.dart
//! (v0.9.4): "Loon conditional rewrites", "JSON edits", "jq rewrites" and the
//! Loon script and mock cases.
use super::{parse, Content, SkipReason};
use std::collections::BTreeMap;

fn read(lines: &str) -> Content {
    parse(
        &format!("[Rewrite]\n{lines}"),
        &BTreeMap::new(),
        &BTreeMap::from([
            ("https://cdn.test/s.js".into(), "s0.js".into()),
            ("https://cdn.test/m.json".into(), "m0.json".into()),
        ]),
    )
}

fn reasons(c: &Content) -> Vec<&SkipReason> {
    c.skipped.iter().map(|s| &s.reason).collect()
}

#[test]
fn url_conditions_and_actions_become_the_core_lists() {
    let c = read(
        r#"request if ${url} ~= /^https:\/\/old\.example\.com(\/.*)$/ as m then url.replace("https://new.example.com${m.1}")
request if ${url} ~= /^http:\/\/example\.com/ then redirect(302, "https://api.example.com")
request if ${url} ~= /^https:\/\/a\.com\/(ad|track)/i || ${url} == "https://b.com/x" then reject_dict(200)
request if ${url} ~= /^https:\/\/a\.com\/legal/ then reject(451, "Unavailable for legal reasons")
request if ${url} ~= /^https:\/\/a\.com\/h/ then request.header.set("X-Loon", "true") | request.header.del(["Cookie", "Referer"])
response if ${url} ~= /^https:\/\/a\.com\/b/ then response.body.replace(/"enabled":\s*(false)/, "\"enabled\":true") | response.json.delete("data.ads") | response.json.add("data.items[0].vip", true) | response.json.jq(".data.ads = []")
response if ${url} ~= /^https:\/\/a\.com\/r/ then response.json.replace("data.price", 9.99) | response.header.replace("Server", /nginx(\d)/, "srv$1")
response if ${url} ~= /^https:\/\/a\.com\/m$/ then response.body.mock("json", `{"code":0}`, 200)
response if ${url} ~= /^https:\/\/a\.com\/f$/ then response.body.mock_file("json", "https://cdn.test/m.json")
request if ${url} ~= /^https:\/\/a\.com\/s/ then script("https://cdn.test/s.js", "k=v") with tag="S", timeout=10, requires_body=true"#,
    );
    assert_eq!(
        c.mitm.url_rewrite,
        [
            r"^https:\/\/old\.example\.com(\/.*)$ https://new.example.com$1 header",
            r"^http:\/\/example\.com https://api.example.com 302",
        ]
    );
    assert_eq!(
        c.mitm.header_rewrite,
        [
            r"http-request ^https:\/\/a\.com\/h header-del X-Loon",
            r"http-request ^https:\/\/a\.com\/h header-add X-Loon true",
            r"http-request ^https:\/\/a\.com\/h header-del Cookie",
            r"http-request ^https:\/\/a\.com\/h header-del Referer",
            r"http-response ^https:\/\/a\.com\/r header-replace-regex Server nginx(\d) srv$1",
        ]
    );
    assert_eq!(
        c.mitm.body_rewrite,
        [
            r#"http-response ^https:\/\/a\.com\/b "\"enabled\":\s*(false)" "\"enabled\":true""#,
            r"http-response-jq ^https:\/\/a\.com\/b del(.data.ads)",
            r"http-response-jq ^https:\/\/a\.com\/b .data.items[0].vip = true",
            r"http-response-jq ^https:\/\/a\.com\/b .data.ads = []",
            r"http-response-jq ^https:\/\/a\.com\/r if .data.price != null then .data.price = 9.99 else . end",
        ]
    );
    assert_eq!(
        c.mitm.map_local,
        [
            r#"(?:(?i:^https:\/\/a\.com\/(ad|track)))|(?:^https://b\.com/x$) data-type="text" data="{}" status-code="200" header="Content-Type:application/json""#,
            r#"^https:\/\/a\.com\/legal data-type="text" data="Unavailable for legal reasons" status-code="451""#,
            r#"^https:\/\/a\.com\/m$ data-type="text" data="{\"code\":0}" status-code="200" header="Content-Type:application/json""#,
            r#"^https:\/\/a\.com\/f$ data-type="file" data="m0.json" header="Content-Type:application/json""#,
        ]
    );
    assert_eq!(
        c.mitm.script,
        [r#"S = type=http-request,pattern=^https:\/\/a\.com\/s,script-path=s0.js,requires-body=true,timeout=10,argument="k=v""#]
    );
    assert!(c.declared_script_lines.is_empty());
    assert!(c.skipped.is_empty());
}

#[test]
fn the_method_and_headers_are_matched_on_the_request_head() {
    let c = read(
        r#"request if ${url} ~= /^https:\/\/a\.com\/api/ && ${request.method} == "POST" then reject_dict(200)
request if ${url} ~= /^https:\/\/a\.com\/ua/ && ${request.header['User-Agent']} ~= /httpdns/i then reject(200)
request if ${url} ~= /^https:\/\/a\.com\/x/ && ${request.method} == "GET" then request.header.del("X")
request if ${url} ~= /^https:\/\/a\.com\/y/ && ${request.method} == "GET" then reject(403)
response if ${url} ~= /^https:\/\/a\.com\/z/ && ${response.status} == 200 then response.header.del("X")
request if ${url} ~= /^https:\/\/a\.com\/q/ then request.body.mock("json", "{}")
request if ${url} then reject(200)"#,
    );
    assert_eq!(
        c.mitm.url_rewrite,
        [
            r#"^https:\/\/a\.com\/api "^(?=POST )" url-and-header reject-dict"#,
            r#"^https:\/\/a\.com\/ua "^(?=[\s\S]*\r\n(?i:User-Agent): [^\r\n]*(?:(?i:httpdns))[^\r\n]*\r\n)" url-and-header reject-200"#,
        ]
    );
    assert_eq!(
        c.mitm.header_rewrite,
        [
            r#"http-request ^https:\/\/a\.com\/x request-head "^(?=GET )" header-del X"#,
            r#"http-response ^https:\/\/a\.com\/z response-head "^(?=\S+ 200(?: |\r\n))" header-del X"#,
        ]
    );
    assert_eq!(
        c.mitm.map_local,
        [r#"^https:\/\/a\.com\/y request-head "^(?=GET )" data-type="text" data="" status-code="403""#]
    );
    assert_eq!(
        c.mitm.request_body_mock,
        [r#"^https:\/\/a\.com\/q data-type="text" data="{}" header="Content-Type:application/json""#]
    );
    assert_eq!(reasons(&c), [&SkipReason::Unreadable]);
}

#[test]
fn the_status_and_both_heads_are_matched_on_a_response() {
    let c = read(
        r#"response if ${url} ~= /^https:\/\/api\.example\.com\/profile$/ && ${response.status} == 200 then response.json.replace("data.vip", true)
response if ${url} ~= /^https:\/\/a\.com\/c/ && ${response.header['Content-Type']} ~= /json/i && ${request.method} == "POST" then response.json.delete("ads") | response.header.set("Cache-Control", "no-store")
response if ${url} ~= /^https:\/\/a\.com\/s/ && ${response.status} ~= /^30[12]$/ then response.body.replace(/ad/, "")
request if ${url} ~= /^https:\/\/a\.com\/q/ && ${response.status} == 200 then request.header.del("X")
response if ${url} ~= /^https:\/\/a\.com\/m/ && ${response.status} == 200 then response.body.mock("json", "{}")
response if ${url} ~= /^https:\/\/a\.com\/u/ && ${response.status} == 200 then reject(200)"#,
    );
    let json = r#"response-head "^(?=[\s\S]*\r\n(?i:Content-Type): [^\r\n]*(?:(?i:json))[^\r\n]*\r\n)""#;
    assert_eq!(
        c.mitm.body_rewrite,
        [
            r#"http-response-jq ^https:\/\/api\.example\.com\/profile$ response-head "^(?=\S+ 200(?: |\r\n))" if .data.vip != null then .data.vip = true else . end"#.to_string(),
            format!(r#"http-response-jq ^https:\/\/a\.com\/c request-head "^(?=POST )" {json} del(.ads)"#),
            r#"http-response ^https:\/\/a\.com\/s response-head "^(?=\S+ (?:30[12])(?: |\r\n))" ad """#.to_string(),
        ]
    );
    assert_eq!(
        c.mitm.header_rewrite,
        [
            format!(r#"http-response ^https:\/\/a\.com\/c request-head "^(?=POST )" {json} header-del Cache-Control"#),
            format!(r#"http-response ^https:\/\/a\.com\/c request-head "^(?=POST )" {json} header-add Cache-Control no-store"#),
        ]
    );
    assert_eq!(reasons(&c), [&SkipReason::Unreadable, &SkipReason::Unreadable, &SkipReason::Conditional]);
}

#[test]
fn url_tests_and_alternatives_on_one_head_are_joined() {
    let c = read(
        r#"request if ${url} ~= /^https:\/\/api\.example\.com\// && ${url} ~= /ad_id=/ then reject(200)
request if ${url} ~= /^https:\/\/api\.example\.com\/feed/ && (${request.method} == "GET" || ${request.method} == "HEAD") then reject_dict(200)
response if ${url} ~= /^https:\/\/api\.example\.com\/v1/ && (${response.status} == 204 || ${response.header['X-Ad']} == "1") then response.header.del("Set-Cookie")
request if ${url} ~= /^https:\/\/a\.com/ || ${request.method} == "GET" then reject(200)
request if ${url} ~= /a/ as m && ${url} ~= /b/ then url.replace("https://c.com${m.1}")"#,
    );
    assert_eq!(
        c.mitm.map_local,
        [r#"^(?=[\s\S]*?(?:^https:\/\/api\.example\.com\/))(?=[\s\S]*?(?:ad_id=)) data-type="text" data="" status-code="200""#]
    );
    assert_eq!(
        c.mitm.url_rewrite,
        [r#"^https:\/\/api\.example\.com\/feed "^(?:(?=GET )|(?=HEAD ))" url-and-header reject-dict"#]
    );
    assert_eq!(
        c.mitm.header_rewrite,
        [r#"http-response ^https:\/\/api\.example\.com\/v1 response-head "^(?:(?=\S+ 204(?: |\r\n))|(?=[\s\S]*\r\n(?i:X-Ad): 1\r\n))" header-del Set-Cookie"#]
    );
    assert_eq!(reasons(&c), [&SkipReason::Conditional, &SkipReason::Conditional]);
}

#[test]
fn scripts_run_by_the_request_and_response_heads() {
    let c = read(
        r#"request if ${url} ~= /^https:\/\/a\.com\/s/ && ${request.method} == "POST" then script("https://cdn.test/s.js") with tag="S"
response if ${url} ~= /^https:\/\/a\.com\/r/ && ${response.status} == 200 then script("https://cdn.test/s.js") with tag="R""#,
    );
    assert_eq!(
        c.mitm.script,
        [
            r#"S = type=http-request,pattern=^https:\/\/a\.com\/s,request-head="^(?=POST )",script-path=s0.js,timeout=20"#,
            r#"R = type=http-response,pattern=^https:\/\/a\.com\/r,response-head="^(?=\S+ 200(?: |\r\n))",script-path=s0.js,timeout=20"#,
        ]
    );
    assert!(c.skipped.is_empty());
}

#[test]
fn bodies_are_mocked_by_the_request_head() {
    let c = read(
        r#"request if ${url} ~= /^https:\/\/api\.example\.com\/v1\/report/ && ${request.method} == "POST" then request.body.mock("json", `{"events":[]}`)
request if ${url} ~= /^https:\/\/api\.example\.com\/v1\/upload/ then request.body.mock_file("json", "https://cdn.test/m.json")
response if ${url} ~= /^https:\/\/api\.example\.com\/ad/ && ${request.header['User-Agent']} ~= /^Example\// then response.body.mock("json", "{}", 200)"#,
    );
    assert_eq!(
        c.mitm.request_body_mock,
        [
            r#"^https:\/\/api\.example\.com\/v1\/report request-head "^(?=POST )" data-type="text" data="{\"events\":[]}" header="Content-Type:application/json""#,
            r#"^https:\/\/api\.example\.com\/v1\/upload data-type="file" data="m0.json" header="Content-Type:application/json""#,
        ]
    );
    assert_eq!(
        c.mitm.map_local,
        [r#"^https:\/\/api\.example\.com\/ad request-head "^(?=[\s\S]*\r\n(?i:User-Agent): (?:Example\/)[^\r\n]*\r\n)" data-type="text" data="{}" status-code="200" header="Content-Type:application/json""#]
    );
    assert!(c.skipped.is_empty());
}

#[test]
fn legacy_header_add_pairs_split_and_reject_video_is_approximated() {
    let c = read(
        r#"^https://a\.com/x header-add X-A 1 X-B "two words"
^https://a\.com/y header-add X-A 1 X-B
^https://a\.com/v reject-video"#,
    );
    assert_eq!(
        c.mitm.header_rewrite,
        [r"http-request ^https://a\.com/x header-add X-A 1", r#"http-request ^https://a\.com/x header-add X-B "two words""#]
    );
    assert_eq!(c.mitm.url_rewrite, [r"^https://a\.com/v reject-200"]);
    assert_eq!(reasons(&c), [&SkipReason::Unreadable]);
}

#[test]
fn scripts_a_schedule_the_network_or_a_tap_runs() {
    let c = parse(
        r#"[Argument]
region = select,"CN","US",tag=Region
level = input,"2",type=number
cron = input,"0 9 * * *"

[Script]
cron "0 8 * * *" then script("https://cdn.test/cron.js") with tag="Daily Task", timeout=60
cron {cron} then script("https://cdn.test/cron.js", "a=1")
network-changed then script("https://cdn.test/net.js") with tag="Net"
generic then script("https://cdn.test/g.js", {${region}, ${level}}) with tag="Switch"
generic then script("https://cdn.test/g.js") with enable=false
"#,
        &BTreeMap::new(),
        &BTreeMap::from([
            ("https://cdn.test/cron.js".into(), "cron0.js".into()),
            ("https://cdn.test/net.js".into(), "net0.js".into()),
            ("https://cdn.test/g.js".into(), "g0.js".into()),
        ]),
    );
    assert_eq!(
        c.mitm.script,
        [
            r#"Daily Task = type=cron,cronexp="0 8 * * *",script-path=cron0.js,timeout=60"#,
            r#"cron.js = type=cron,cronexp="0 9 * * *",script-path=cron0.js,timeout=300,argument="a=1""#,
            r#"Net = type=event,event-name=network-changed,script-path=net0.js,timeout=300"#,
            r#"Switch = type=generic,script-path=g0.js,timeout=300,argument-json="{\"region\":\"CN\",\"level\":2}""#,
        ]
    );
    assert_eq!(c.declared_script_lines.len(), 5);
    assert_eq!(reasons(&c), [&SkipReason::Disabled]);
}

#[test]
fn legacy_json_lines_become_jq() {
    let c = read(
        r#"^https:\/\/saas-ad\.cloudpnr\.com\/huifuad-base-api\/api\/tactics\/ad$ response-body-json-del data[0] data[1] data[2]
^https:\/\/edith\.xiaohongshu\.com\/api\/sns\/v1\/search\/hot_list$ response-body-json-replace data.items []
^https:\/\/api\.gamer\.com\.tw\/mobile_app\/anime\/v1\/vip_info\.php response-body-json-add expire "2099-02-27\x2005:20:14" type "web" info "∞"
^http://example.com request-body-json-add data.apps[0] {"appName":"loon","appVersion":"3.2.1"} data.category tool
^http://example.com request-body-json-add data.apps[0]
^https?:\/\/api\.a\.com\/feed response-body-json-jq 'del(.data.ad)'
^https?:\/\/api\.a\.com\/post request-body-json-jq '.debug = false'"#,
    );
    assert_eq!(
        c.mitm.body_rewrite,
        [
            r"http-response-jq ^https:\/\/saas-ad\.cloudpnr\.com\/huifuad-base-api\/api\/tactics\/ad$ del(.data[0], .data[1], .data[2])",
            r"http-response-jq ^https:\/\/edith\.xiaohongshu\.com\/api\/sns\/v1\/search\/hot_list$ if .data.items != null then .data.items = [] else . end",
            r#"http-response-jq ^https:\/\/api\.gamer\.com\.tw\/mobile_app\/anime\/v1\/vip_info\.php .expire = "2099-02-27 05:20:14" | .type = "web" | .info = "∞""#,
            r#"http-request-jq ^http://example.com .data.apps[0] = {"appName":"loon","appVersion":"3.2.1"} | .data.category = "tool""#,
            r"http-response-jq ^https?:\/\/api\.a\.com\/feed 'del(.data.ad)'",
            r"http-request-jq ^https?:\/\/api\.a\.com\/post '.debug = false'",
        ]
    );
    assert_eq!(reasons(&c), [&SkipReason::Unreadable]);
}

#[test]
fn stash_json_lines_leave_null_and_false_be() {
    let c = parse(
        r#"name: JSON
http:
  body-rewrite:
    - '^https://api\.zhihu\.com/questions/\d+/feeds\? response-json-del ad_info'
    - ^https:\/\/edith\.xiaohongshu\.com\/api\/sns\/v1\/search\/hot_list$ response-json-replace data.items []
    - ^https://example\.com/meta response-json-add meta.source "proxy" meta.version 1
"#,
        &BTreeMap::new(),
        &BTreeMap::new(),
    );
    assert_eq!(
        c.mitm.body_rewrite,
        [
            r"http-response-jq ^https://api\.zhihu\.com/questions/\d+/feeds\? if (.ad_info | . != null and . != false) then del(.ad_info) else . end",
            r"http-response-jq ^https:\/\/edith\.xiaohongshu\.com\/api\/sns\/v1\/search\/hot_list$ if (.data.items | . != null and . != false) then .data.items = [] else . end",
            r#"http-response-jq ^https://example\.com/meta if .meta.source == null then .meta.source = "proxy" else . end | if .meta.version == null then .meta.version = 1 else . end"#,
        ]
    );
    assert!(c.skipped.is_empty());
}

#[test]
fn a_request_body_is_mocked_with_mock_request_body() {
    let c = read(r#"^https?://api\.example\.com/log mock-request-body data-type=json data="{\"a\":1}" status-code=200"#);
    assert_eq!(
        c.mitm.request_body_mock,
        [r#"^https?://api\.example\.com/log data-type="text" data="{\"a\":1}" header="Content-Type:application/json""#]
    );
    assert!(c.mitm.map_local.is_empty());
    assert!(c.skipped.is_empty());
}
