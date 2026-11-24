//! FlClash v0.9.4 `lib/common/mitm_network.dart` (5766b05) with the
//! `[General]`, `[Host]` and Stash `dns:` readers of `mitm_module.dart`:
//! the DNS, TUN and system proxy settings a module changes. A module is
//! specific where the app's overrides are general, so it goes over both
//! them and the profile.
use serde_yaml::{Mapping, Value};
use std::net::IpAddr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Nameserver,
    DefaultNameserver,
    FakeIpFilter,
    NameserverPolicy,
    Hosts,
    RouteAddress,
    RouteExcludeAddress,
    BypassDomain,
}

impl Key {
    pub fn path(self) -> &'static str {
        match self {
            Key::Nameserver => "nameserver",
            Key::DefaultNameserver => "default-nameserver",
            Key::FakeIpFilter => "fake-ip-filter",
            Key::NameserverPolicy => "nameserver-policy",
            Key::Hosts => "hosts",
            Key::RouteAddress => "route-address",
            Key::RouteExcludeAddress => "route-exclude-address",
            Key::BypassDomain => "bypass-domain",
        }
    }

    /// module_editor.dart mitmNetworkChangeTitle.
    pub fn title(self) -> &'static str {
        match self {
            Key::Nameserver => "Nameserver",
            Key::DefaultNameserver => "Default Nameserver",
            Key::FakeIpFilter => "Fake-IP 过滤",
            Key::NameserverPolicy => "Nameserver Policy",
            Key::Hosts => "Hosts",
            Key::RouteAddress => "路由地址",
            Key::RouteExcludeAddress => "排除路由地址",
            Key::BypassDomain => "排除域名",
        }
    }
}

/// MitmListEdit: what goes before the current list, whether the list is
/// replaced, and what goes after.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListEdit {
    pub replace: bool,
    pub before: Vec<String>,
    pub after: Vec<String>,
}

fn unique(items: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in items {
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

impl ListEdit {
    pub fn values(&self) -> Vec<String> {
        self.before.iter().chain(&self.after).cloned().collect()
    }

    pub fn apply_to(&self, current: &[String]) -> Vec<String> {
        let kept: &[String] = if self.replace { &[] } else { current };
        unique(self.before.iter().chain(kept).chain(&self.after).cloned())
    }

    pub fn then(&self, next: &ListEdit) -> ListEdit {
        if next.replace {
            return next.clone();
        }
        ListEdit {
            replace: self.replace,
            before: next.before.iter().chain(&self.before).cloned().collect(),
            after: self.after.iter().chain(&next.after).cloned().collect(),
        }
    }
}

/// One change for the consent prompt (MitmNetworkChange).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub key: Key,
    pub entry: Option<String>,
    pub values: Vec<String>,
    pub edit: Option<ListEdit>,
}

impl Change {
    /// module_editor.dart mitmNetworkChangeValue.
    pub fn value_text(&self) -> String {
        if let Some(entry) = &self.entry {
            return format!("{entry} → {}", self.values.join(", "));
        }
        let Some(edit) = &self.edit else {
            return format!("添加 {}", self.values.join(", "));
        };
        if edit.replace {
            return format!("替换为 {}", edit.values().join(", "));
        }
        let mut lines = Vec::new();
        if !edit.before.is_empty() {
            lines.push(format!("在前面添加 {}", edit.before.join(", ")));
        }
        if !edit.after.is_empty() {
            lines.push(format!("添加 {}", edit.after.join(", ")));
        }
        lines.join("\n")
    }

    /// MitmNetworkChange.replaces: an entry always replaces the user's.
    pub fn replaces(&self) -> bool {
        self.entry.is_some() || self.edit.as_ref().is_some_and(|e| e.replace)
    }

    /// MitmNetworkChange.replacedBy: a later module replaces this change.
    pub fn replaced_by(&self, later: &Network) -> bool {
        let entry = self.entry.as_deref().unwrap_or_default();
        match self.key {
            Key::NameserverPolicy => later.nameserver_policy.iter().any(|(k, _)| k == entry),
            Key::Hosts => later.hosts.iter().any(|(k, _)| k == entry),
            key => later.edit_of(key).is_some_and(|e| e.replace),
        }
    }

    /// providers/mitm.dart mitmChangeOverridesUser: a list goes over the
    /// user's only when it replaces it whole, a per-domain entry only where
    /// the user wrote that domain. Adaptation: the user's settings are the
    /// app overrides (`dns`, `tun`, top-level `hosts`), a key the user set
    /// standing for a listed override key.
    pub fn overrides_user(&self, overrides: &Value) -> bool {
        let dns = |key: &str| overrides.get("dns").and_then(|d| d.get(key)).is_some();
        let entry = self.entry.as_deref().unwrap_or_default();
        match self.key {
            Key::Nameserver | Key::DefaultNameserver | Key::FakeIpFilter => self.replaces() && dns(self.key.path()),
            Key::NameserverPolicy => {
                overrides.get("dns").and_then(|d| d.get("nameserver-policy")).and_then(|p| p.get(entry)).is_some()
            }
            Key::Hosts => overrides.get("hosts").and_then(|h| h.get(entry)).is_some(),
            Key::RouteExcludeAddress => {
                self.replaces() && overrides.get("tun").and_then(|t| t.get("route-exclude-address")).is_some()
            }
            Key::BypassDomain => self.replaces(),
            Key::RouteAddress => false,
        }
    }
}

/// providers/mitm.dart MitmTakeover: the module that last replaces each
/// setting, for the setting's own page to name; a module that only adds to
/// a list leaves it the user's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Takeover {
    pub keys: Vec<(Key, String)>,
    pub hosts: Vec<(String, String)>,
    pub nameserver_policy: Vec<(String, String)>,
}

impl Takeover {
    /// mitmTakeover over the enabled modules in their order.
    pub fn of<'a>(modules: impl IntoIterator<Item = (&'a str, &'a Network)>) -> Self {
        let mut out = Self::default();
        for (name, network) in modules {
            for change in network.changes() {
                let entry = change.entry.clone().unwrap_or_default();
                match change.key {
                    Key::Hosts => put_name(&mut out.hosts, entry, name),
                    Key::NameserverPolicy => put_name(&mut out.nameserver_policy, entry, name),
                    key if change.replaces() => match out.keys.iter_mut().find(|(k, _)| *k == key) {
                        Some(found) => found.1 = name.to_string(),
                        None => out.keys.push((key, name.to_string())),
                    },
                    _ => {}
                }
            }
        }
        out
    }

    pub fn module_of(&self, key: Key) -> Option<&str> {
        self.keys.iter().find(|(k, _)| *k == key).map(|(_, m)| m.as_str())
    }

    /// dns.dart / tun.dart notesOf: what of the listed override keys a
    /// module goes over, as `label: 已被模块 X 覆盖`.
    pub fn notes(&self, page: &str, listed: &[(&str, &str)], section: &Mapping) -> Vec<String> {
        let keys: &[Key] = match page {
            "dns" => &[Key::Nameserver, Key::DefaultNameserver, Key::FakeIpFilter],
            "tun" => &[Key::RouteExcludeAddress],
            _ => &[],
        };
        let mut notes = Vec::new();
        for (path, label) in listed {
            if let Some(module) = keys.iter().find(|k| k.path() == *path).and_then(|k| self.module_of(*k)) {
                notes.push(format!("{label}: 已被模块 {module} 覆盖"));
            }
        }
        if page == "dns" && listed.iter().any(|(p, _)| *p == "nameserver-policy") {
            let policy = section.get("nameserver-policy");
            for (domain, module) in &self.nameserver_policy {
                if policy.and_then(|p| p.get(domain.as_str())).is_some() {
                    notes.push(format!("{domain}: 已被模块 {module} 覆盖"));
                }
            }
        }
        notes
    }
}

fn put_name(map: &mut Vec<(String, String)>, key: String, name: &str) {
    match map.iter_mut().find(|(k, _)| *k == key) {
        Some(found) => found.1 = name.to_string(),
        None => map.push((key, name.to_string())),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Network {
    pub nameserver: Option<ListEdit>,
    pub default_nameserver: Option<ListEdit>,
    pub fake_ip_filter: Option<ListEdit>,
    /// Keys in the order the module wrote them; a later one replaces.
    pub nameserver_policy: Vec<(String, Vec<String>)>,
    pub hosts: Vec<(String, Vec<String>)>,
    pub route_address: Vec<String>,
    pub route_exclude_address: Option<ListEdit>,
    pub bypass_domain: Option<ListEdit>,
}

fn put(map: &mut Vec<(String, Vec<String>)>, key: String, value: Vec<String>) {
    if let Some(entry) = map.iter_mut().find(|(k, _)| *k == key) {
        entry.1 = value;
    } else {
        map.push((key, value));
    }
}

fn list_of(value: &Value) -> Vec<String> {
    match value {
        Value::Sequence(items) => items
            .iter()
            .map(|item| match item {
                Value::String(s) => s.clone(),
                other => serde_yaml::to_string(other).unwrap_or_default().trim().to_string(),
            })
            .collect(),
        Value::String(s) if !s.is_empty() => vec![s.clone()],
        _ => Vec::new(),
    }
}

fn sequence(items: Vec<String>) -> Value {
    Value::Sequence(items.into_iter().map(Value::String).collect())
}

impl Network {
    pub fn is_empty(&self) -> bool {
        self.changes().is_empty()
    }

    pub fn edit_of(&self, key: Key) -> Option<&ListEdit> {
        match key {
            Key::Nameserver => self.nameserver.as_ref(),
            Key::DefaultNameserver => self.default_nameserver.as_ref(),
            Key::FakeIpFilter => self.fake_ip_filter.as_ref(),
            Key::RouteExcludeAddress => self.route_exclude_address.as_ref(),
            Key::BypassDomain => self.bypass_domain.as_ref(),
            _ => None,
        }
    }

    pub fn changes(&self) -> Vec<Change> {
        let edit = |key| self.edit_of(key).map(|e| Change { key, entry: None, values: Vec::new(), edit: Some(e.clone()) });
        let mut out: Vec<Change> = [Key::Nameserver, Key::DefaultNameserver, Key::FakeIpFilter].into_iter().filter_map(edit).collect();
        for (entry, values) in &self.nameserver_policy {
            out.push(Change { key: Key::NameserverPolicy, entry: Some(entry.clone()), values: values.clone(), edit: None });
        }
        for (entry, values) in &self.hosts {
            out.push(Change { key: Key::Hosts, entry: Some(entry.clone()), values: values.clone(), edit: None });
        }
        if !self.route_address.is_empty() {
            out.push(Change { key: Key::RouteAddress, entry: None, values: self.route_address.clone(), edit: None });
        }
        out.extend([Key::RouteExcludeAddress, Key::BypassDomain].into_iter().filter_map(edit));
        out
    }

    /// MitmNetwork.merge: enabled modules in their order.
    pub fn merge<'a>(modules: impl IntoIterator<Item = &'a Network>) -> Network {
        let modules: Vec<&Network> = modules.into_iter().collect();
        let fold = |of: &dyn Fn(&Network) -> Option<&ListEdit>| {
            modules.iter().fold(None::<ListEdit>, |merged, module| match of(module) {
                Some(next) => Some(merged.map_or_else(|| next.clone(), |m| m.then(next))),
                None => merged,
            })
        };
        let mut out = Network {
            nameserver: fold(&|m| m.nameserver.as_ref()),
            default_nameserver: fold(&|m| m.default_nameserver.as_ref()),
            fake_ip_filter: fold(&|m| m.fake_ip_filter.as_ref()),
            route_exclude_address: fold(&|m| m.route_exclude_address.as_ref()),
            bypass_domain: fold(&|m| m.bypass_domain.as_ref()),
            ..Default::default()
        };
        for module in &modules {
            for (k, v) in &module.nameserver_policy {
                put(&mut out.nameserver_policy, k.clone(), v.clone());
            }
            for (k, v) in &module.hosts {
                put(&mut out.hosts, k.clone(), v.clone());
            }
        }
        out.route_address = unique(modules.iter().flat_map(|m| m.route_address.iter().cloned()));
        out
    }

    /// task.dart: hosts, then applyToDns.
    pub fn apply(&self, config: &mut Value) {
        if !self.hosts.is_empty() {
            if !config["hosts"].is_mapping() {
                config["hosts"] = Mapping::new().into();
            }
            for (host, targets) in &self.hosts {
                config["hosts"][host.as_str()] = if targets.len() == 1 { targets[0].clone().into() } else { sequence(targets.clone()) };
            }
        }
        let has_dns = [Key::Nameserver, Key::DefaultNameserver, Key::FakeIpFilter].iter().any(|k| self.edit_of(*k).is_some()) || !self.nameserver_policy.is_empty();
        if !has_dns {
            return;
        }
        if !config["dns"].is_mapping() {
            config["dns"] = Mapping::new().into();
        }
        let dns = &mut config["dns"];
        for key in [Key::Nameserver, Key::DefaultNameserver, Key::FakeIpFilter] {
            if let Some(edit) = self.edit_of(key) {
                let current = list_of(&dns[key.path()]);
                dns[key.path()] = sequence(edit.apply_to(&current));
            }
        }
        if !self.nameserver_policy.is_empty() {
            if !dns["nameserver-policy"].is_mapping() {
                dns["nameserver-policy"] = Mapping::new().into();
            }
            for (domain, servers) in &self.nameserver_policy {
                dns["nameserver-policy"][domain.as_str()] = sequence(servers.clone());
            }
        }
    }

    /// applyToTun: included routes only widen a list that names any.
    pub fn apply_to_tun(&self, config: &mut Value) {
        if self.route_address.is_empty() && self.route_exclude_address.is_none() {
            return;
        }
        if !config["tun"].is_mapping() {
            config["tun"] = Mapping::new().into();
        }
        let tun = &mut config["tun"];
        let included = list_of(&tun["route-address"]);
        if !self.route_address.is_empty() && !included.is_empty() {
            tun["route-address"] = sequence(unique(included.into_iter().chain(self.route_address.iter().cloned())));
        }
        if let Some(edit) = &self.route_exclude_address {
            let current = list_of(&tun["route-exclude-address"]);
            tun["route-exclude-address"] = sequence(edit.apply_to(&current));
        }
    }
}

/// mitmDnsServer: the forms Surge, Loon and Stash write, as mihomo reads them.
pub fn dns_server(server: &str) -> Option<String> {
    let value = server.trim();
    if value == "system" || value == "syslib" {
        return Some("system://".into());
    }
    if let Some(rest) = value.strip_prefix("h3://") {
        let url = format!("https://{rest}");
        return Some(if url.contains('#') { format!("{url}&h3=true") } else { format!("{url}#h3=true") });
    }
    let schemes = ["udp", "tcp", "tls", "https", "http", "quic", "system", "dhcp", "rcode"];
    if let Some((scheme, rest)) = value.split_once("://") {
        return (schemes.contains(&scheme) && !rest.is_empty() && !rest.contains(char::is_whitespace)).then(|| value.to_string());
    }
    address_of(value).map(|_| value.to_string())
}

/// `[address]:port`, `address:port` (IPv4) or an address alone.
fn address_of(value: &str) -> Option<IpAddr> {
    if let Ok(ip) = value.parse::<IpAddr>() {
        return Some(ip);
    }
    if let Some(rest) = value.strip_prefix('[') {
        let (ip, port) = rest.split_once(']')?;
        let port = port.strip_prefix(':').unwrap_or(port);
        if !port.is_empty() && (port.len() > 5 || !port.bytes().all(|b| b.is_ascii_digit())) {
            return None;
        }
        return ip.parse().ok();
    }
    let (ip, port) = value.rsplit_once(':')?;
    (port.len() <= 5 && !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit())).then(|| ip.parse::<std::net::Ipv4Addr>().ok().map(IpAddr::V4)).flatten()
}

/// isMitmPlainDnsServer.
pub fn plain_dns_server(server: &str) -> bool {
    server == "system://" || address_of(server).is_some()
}

pub fn cidr(value: &str) -> bool {
    let Some((ip, bits)) = value.split_once('/') else { return false };
    let Ok(ip) = ip.parse::<IpAddr>() else { return false };
    let max = if ip.is_ipv4() { 32 } else { 128 };
    bits.parse::<u8>().is_ok_and(|b| b <= max)
}

/// mitmRoute: an address alone reads as a host route.
pub fn route(route: &str) -> Option<String> {
    let value = route.trim();
    if cidr(value) {
        return Some(value.into());
    }
    let ip = value.parse::<IpAddr>().ok()?;
    Some(format!("{value}/{}", if ip.is_ipv4() { 32 } else { 128 }))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Plain,
    Replace,
    Insert,
    Append,
}

/// What `[General]`, `[Host]` and a Stash `dns:` add up to while a module
/// is read; [`Builder::finish`] gives the module's network.
#[derive(Clone, Debug, Default)]
pub struct Builder {
    edits: Vec<(&'static str, Mark, Vec<String>)>,
    general_keys: Vec<String>,
    nameserver_policy: Vec<(String, Vec<String>)>,
    hosts: Vec<(String, Vec<String>)>,
    route_address: Vec<String>,
}

const PLAIN_DNS: &str = "dns-server";
const ENCRYPTED_DNS: &str = "encrypted-dns-server";
const LOON_GENERAL_KEYS: [&str; 6] = ["doh-server", "doh3-server", "doq-server", "bypass-tun", "include-tun", "real-ip"];
pub const LOON_SECTIONS: [&str; 4] = ["rewrite", "argument", "remote rule", "plugin"];

fn host_name(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_alphanumeric() || b"*+._-".contains(&b))
}

/// Why a line was not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    Unreadable,
    Setting,
}

impl Builder {
    fn edit(&mut self, key: &'static str, mark: Mark, values: Vec<String>) {
        self.edits.push((key, mark, values));
    }

    /// `[General]` keys a Surge module or a Loon plugin may set; force-http-
    /// engine-hosts goes to the hostnames the caller holds.
    pub fn read_general(&mut self, line: &str, hostnames: &mut Vec<String>) -> Result<(), Refused> {
        let (key, value) = line.split_once('=').ok_or(Refused::Unreadable)?;
        let key = key.trim().to_ascii_lowercase();
        let mut value = value.trim();
        let mut mark = Mark::Plain;
        for (prefix, marked) in [("%INSERT%", Mark::Insert), ("%APPEND%", Mark::Append)] {
            if let Some(rest) = value.strip_prefix(prefix) {
                value = rest;
                mark = marked;
            }
        }
        self.general_keys.push(key.clone());
        let items: Vec<String> = value.split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect();
        let read = |parse: fn(&str) -> Option<String>| -> Result<Vec<String>, Refused> {
            items.iter().map(|i| parse(i).ok_or(Refused::Unreadable)).collect()
        };
        match key.as_str() {
            "dns-server" => {
                let servers = read(dns_server)?;
                self.edit(PLAIN_DNS, mark, servers);
            }
            "encrypted-dns-server" | "doh-server" | "doh3-server" | "doq-server" => {
                let servers = read(dns_server)?;
                self.edit(ENCRYPTED_DNS, mark, servers);
            }
            "skip-proxy" => self.edit(Key::BypassDomain.path(), mark, items),
            "tun-excluded-routes" | "bypass-tun" => {
                let routes = read(route)?;
                self.edit(Key::RouteExcludeAddress.path(), mark, routes);
            }
            "tun-included-routes" | "include-tun" => {
                let routes = read(route)?;
                self.route_address.extend(routes);
            }
            "always-real-ip" | "real-ip" => self.edit(Key::FakeIpFilter.path(), mark, items),
            "force-http-engine-hosts" => hostnames.extend(items),
            _ => return Err(Refused::Setting),
        }
        Ok(())
    }

    /// `[Host]`: `domain = address[, address]`, `domain = alias` or
    /// `domain = server:dns-server`.
    pub fn read_host(&mut self, line: &str) -> Result<(), Refused> {
        let (host, value) = line.split_once('=').map(|(h, v)| (h.trim(), v.trim())).unwrap_or(("", ""));
        if !host_name(host) || value.is_empty() {
            return Err(Refused::Unreadable);
        }
        if value.len() >= 7 && value[..7].eq_ignore_ascii_case("server:") {
            let server = dns_server(&value[7..]).ok_or(Refused::Unreadable)?;
            put(&mut self.nameserver_policy, host.into(), vec![server]);
            return Ok(());
        }
        let targets: Vec<String> = value.split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect();
        if !targets.iter().all(|t| t.parse::<IpAddr>().is_ok() || host_name(t)) {
            return Err(Refused::Unreadable);
        }
        put(&mut self.hosts, host.into(), targets);
        Ok(())
    }

    /// _readStashDns: an override's list goes ahead of the profile's unless
    /// the key is marked `#!append` or `#!replace` in a comment. Returns the
    /// keys it did not take, with why.
    pub fn read_stash_dns(&mut self, dns: &Mapping, text: &str) -> Vec<(String, Refused)> {
        let mark_of = |key: &str| {
            for line in text.lines() {
                let trimmed = line.trim_start();
                if line.len() > trimmed.len() && trimmed.starts_with(&format!("{key}:")) {
                    if let Some(comment) = trimmed.split_once("#!").map(|(_, c)| c.trim()) {
                        if comment.starts_with("replace") {
                            return Mark::Replace;
                        }
                        if comment.starts_with("append") {
                            return Mark::Append;
                        }
                    }
                }
            }
            Mark::Insert
        };
        let strings = |value: &Value| match value {
            Value::Sequence(_) => list_of(value).into_iter().map(|s| s.trim().to_string()).collect::<Vec<_>>(),
            Value::Null => Vec::new(),
            other => vec![list_of(&Value::Sequence(vec![other.clone()])).remove(0).trim().to_string()],
        };
        let mut refused = Vec::new();
        for (key, value) in dns {
            let Some(key) = key.as_str() else { continue };
            match key {
                "nameserver" | "default-nameserver" => {
                    let servers: Option<Vec<String>> = strings(value).iter().map(|s| dns_server(s)).collect();
                    match servers {
                        Some(servers) => self.edit(if key == "nameserver" { PLAIN_DNS } else { "default-nameserver" }, mark_of(key), servers),
                        None => refused.push((format!("{key}: {}", strings(value).join(", ")), Refused::Unreadable)),
                    }
                }
                "fake-ip-filter" => self.edit(Key::FakeIpFilter.path(), mark_of(key), strings(value)),
                "nameserver-policy" if value.is_mapping() => {
                    for (domain, servers) in value.as_mapping().into_iter().flatten() {
                        let domain = domain.as_str().unwrap_or_default().to_string();
                        let read: Option<Vec<String>> = strings(servers).iter().map(|s| dns_server(s)).collect();
                        match read.filter(|r| !r.is_empty()) {
                            Some(read) => put(&mut self.nameserver_policy, domain, read),
                            None => refused.push((format!("{domain}: {}", strings(servers).join(", ")), Refused::Unreadable)),
                        }
                    }
                }
                _ => refused.push((key.to_string(), Refused::Setting)),
            }
        }
        refused
    }

    /// _network: a Loon plugin adds to the profile's lists; a Surge module
    /// replaces them unless marked. With encrypted servers set, Surge reads
    /// its plain ones only for their domains: mihomo's default-nameserver.
    pub fn finish(&self, sections: &[String]) -> Network {
        let loon = sections.iter().any(|s| LOON_SECTIONS.contains(&s.as_str())) || self.general_keys.iter().any(|k| LOON_GENERAL_KEYS.contains(&k.as_str()));
        let edit = |key: &str| {
            let mut merged: Option<ListEdit> = None;
            for (k, mark, values) in &self.edits {
                if *k != key {
                    continue;
                }
                let next = match mark {
                    Mark::Insert => ListEdit { before: values.clone(), ..Default::default() },
                    Mark::Append => ListEdit { after: values.clone(), ..Default::default() },
                    Mark::Plain if loon => ListEdit { after: values.clone(), ..Default::default() },
                    Mark::Plain | Mark::Replace => ListEdit { replace: true, before: values.clone(), ..Default::default() },
                };
                merged = Some(merged.map_or_else(|| next.clone(), |m| m.then(&next)));
            }
            merged
        };
        let plain = edit(PLAIN_DNS);
        let encrypted = edit(ENCRYPTED_DNS);
        let bootstrap = match (&plain, &encrypted) {
            (Some(plain), Some(_)) if !loon => Some(ListEdit {
                replace: plain.replace,
                before: plain.before.iter().filter(|s| plain_dns_server(s)).cloned().collect(),
                after: plain.after.iter().filter(|s| plain_dns_server(s)).cloned().collect(),
            }),
            _ => None,
        };
        let nameserver = match (plain, encrypted) {
            (plain, None) => plain,
            (Some(plain), Some(encrypted)) if loon => Some(plain.then(&encrypted)),
            (_, Some(encrypted)) => Some(encrypted),
        };
        Network {
            nameserver,
            default_nameserver: edit(Key::DefaultNameserver.path()).or(bootstrap),
            fake_ip_filter: edit(Key::FakeIpFilter.path()),
            nameserver_policy: self.nameserver_policy.clone(),
            hosts: self.hosts.clone(),
            route_address: self.route_address.clone(),
            route_exclude_address: edit(Key::RouteExcludeAddress.path()),
            bypass_domain: edit(Key::BypassDomain.path()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overriding_and_takeover_follow_upstream() {
        let mut first = Network::default();
        first.nameserver = Some(ListEdit { replace: true, before: vec![], after: vec!["1.1.1.1".into()] });
        first.fake_ip_filter = Some(ListEdit { replace: false, before: vec![], after: vec!["a.example".into()] });
        first.hosts = vec![("h.example".into(), vec!["1.2.3.4".into()])];
        first.bypass_domain = Some(ListEdit { replace: true, before: vec![], after: vec!["*.lan".into()] });
        let mut second = Network::default();
        second.nameserver = Some(ListEdit { replace: true, before: vec![], after: vec!["8.8.8.8".into()] });
        let overrides: Value = serde_yaml::from_str("dns: {nameserver: [x], fake-ip-filter: [y]}\nhosts: {h.example: 1.1.1.1}\n").unwrap();
        let mine: Vec<(Key, bool, bool)> = first
            .changes()
            .iter()
            .map(|c| (c.key, c.overrides_user(&overrides), c.replaced_by(&second)))
            .collect();
        assert_eq!(
            mine,
            [
                (Key::Nameserver, true, true),
                // Only adding to the user's list leaves it theirs.
                (Key::FakeIpFilter, false, false),
                (Key::Hosts, true, false),
                (Key::BypassDomain, true, false),
            ]
        );
        let takeover = Takeover::of([("A", &first), ("B", &second)]);
        assert_eq!(takeover.module_of(Key::Nameserver), Some("B"));
        assert_eq!(takeover.module_of(Key::FakeIpFilter), None);
        assert_eq!(takeover.module_of(Key::BypassDomain), Some("A"));
        assert_eq!(takeover.hosts, [("h.example".to_string(), "A".to_string())]);
        let notes = takeover.notes("dns", &[("nameserver", "Nameserver"), ("fake-ip-filter", "Fake-IP过滤")], &Mapping::new());
        assert_eq!(notes, ["Nameserver: 已被模块 B 覆盖"]);
    }

    fn general(lines: &[&str], sections: &[&str]) -> Network {
        let mut builder = Builder::default();
        let mut hostnames = Vec::new();
        for line in lines {
            builder.read_general(line, &mut hostnames).unwrap();
        }
        builder.finish(&sections.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn surge_replaces_and_loon_appends_with_plain_servers_as_bootstrap() {
        let surge = general(&["dns-server = 223.5.5.5, system", "encrypted-dns-server = https://dns.example/dns-query", "skip-proxy = %APPEND% *.lan"], &[]);
        assert_eq!(surge.nameserver, Some(ListEdit { replace: true, before: vec!["https://dns.example/dns-query".into()], after: vec![] }));
        assert_eq!(surge.default_nameserver, Some(ListEdit { replace: true, before: vec!["223.5.5.5".into(), "system://".into()], after: vec![] }));
        assert_eq!(surge.bypass_domain, Some(ListEdit { replace: false, before: vec![], after: vec!["*.lan".into()] }));
        let loon = general(&["dns-server = 1.1.1.1", "doh-server = https://dns.example/dns-query"], &["plugin"]);
        assert_eq!(loon.nameserver, Some(ListEdit { replace: false, before: vec![], after: vec!["1.1.1.1".into(), "https://dns.example/dns-query".into()] }));
        assert_eq!(loon.default_nameserver, None);
        let routes = general(&["tun-excluded-routes = 10.0.0.0/8, 192.168.1.1", "tun-included-routes = 1.1.1.1", "always-real-ip = *.lan"], &[]);
        assert_eq!(routes.route_exclude_address.unwrap().values(), ["10.0.0.0/8", "192.168.1.1/32"]);
        assert_eq!(routes.route_address, ["1.1.1.1/32"]);
        assert!(routes.fake_ip_filter.unwrap().replace);
        assert_eq!(Builder::default().read_general("dns-server = not a server", &mut Vec::new()), Err(Refused::Unreadable));
        assert_eq!(Builder::default().read_general("loglevel = notify", &mut Vec::new()), Err(Refused::Setting));
    }

    #[test]
    fn hosts_and_servers_read_like_upstream() {
        let mut builder = Builder::default();
        builder.read_host("ad.example = 0.0.0.0").unwrap();
        builder.read_host("*.corp = server:10.0.0.53").unwrap();
        assert_eq!(builder.read_host("bad host = 1.1.1.1"), Err(Refused::Unreadable));
        let network = builder.finish(&[]);
        assert_eq!(network.hosts, [("ad.example".to_string(), vec!["0.0.0.0".to_string()])]);
        assert_eq!(network.nameserver_policy, [("*.corp".to_string(), vec!["10.0.0.53".to_string()])]);
        assert_eq!(dns_server("h3://dns.example/q").as_deref(), Some("https://dns.example/q#h3=true"));
        assert_eq!(dns_server("[2001:db8::1]:53").as_deref(), Some("[2001:db8::1]:53"));
        assert_eq!(dns_server("1.1.1.1:53").as_deref(), Some("1.1.1.1:53"));
        assert!(dns_server("dns.example").is_none());
    }

    #[test]
    fn merged_edits_apply_over_the_config() {
        let a = general(&["dns-server = %INSERT% 1.1.1.1", "tun-included-routes = 8.8.8.8"], &[]);
        let mut b = general(&["dns-server = %APPEND% 9.9.9.9", "tun-excluded-routes = %APPEND% 10.0.0.0/8"], &[]);
        b.hosts.push(("a.example".into(), vec!["127.0.0.1".into(), "::1".into()]));
        let merged = Network::merge([&a, &b]);
        let mut config: Value = serde_yaml::from_str("dns: {nameserver: [223.5.5.5]}\ntun: {route-address: [0.0.0.0/1], route-exclude-address: [192.168.0.0/16]}").unwrap();
        merged.apply(&mut config);
        merged.apply_to_tun(&mut config);
        assert_eq!(list_of(&config["dns"]["nameserver"]), ["1.1.1.1", "223.5.5.5", "9.9.9.9"]);
        assert_eq!(list_of(&config["hosts"]["a.example"]), ["127.0.0.1", "::1"]);
        assert_eq!(list_of(&config["tun"]["route-address"]), ["0.0.0.0/1", "8.8.8.8/32"]);
        assert_eq!(list_of(&config["tun"]["route-exclude-address"]), ["192.168.0.0/16", "10.0.0.0/8"]);
        // An empty included list already routes everything.
        let mut open: Value = serde_yaml::from_str("tun: {}").unwrap();
        merged.apply_to_tun(&mut open);
        assert!(open["tun"]["route-address"].is_null());
        let replace = ListEdit { replace: true, before: vec!["x".into()], after: vec![] };
        assert_eq!(ListEdit { before: vec!["a".into()], ..Default::default() }.then(&replace), replace);
        assert_eq!(merged.changes().len(), 4);
        assert_eq!(merged.changes()[0].value_text(), "在前面添加 1.1.1.1\n添加 9.9.9.9");
    }

    #[test]
    fn stash_dns_goes_ahead_unless_marked() {
        let text = "dns:\n  nameserver: #!replace\n    - 1.1.1.1\n  fake-ip-filter:\n    - '*.lan'\n  nameserver-policy:\n    corp.example: 10.0.0.53\n  ipv6: true\n";
        let doc: Value = serde_yaml::from_str(text).unwrap();
        let mut builder = Builder::default();
        let refused = builder.read_stash_dns(doc["dns"].as_mapping().unwrap(), text);
        assert_eq!(refused, [("ipv6".to_string(), Refused::Setting)]);
        let network = builder.finish(&[]);
        assert!(network.nameserver.unwrap().replace);
        assert_eq!(network.fake_ip_filter, Some(ListEdit { replace: false, before: vec!["*.lan".into()], after: vec![] }));
        assert_eq!(network.nameserver_policy, [("corp.example".to_string(), vec!["10.0.0.53".to_string()])]);
    }
}
