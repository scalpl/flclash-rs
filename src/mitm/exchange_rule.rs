//! features/connection/mitm_exchange_menu.dart: menu capabilities and drafts.
use super::{base64, body, module::links, MitmBody, MitmExchange, MitmExchangeSummary};
use anyhow::{bail, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Clone, Default)]
pub struct Menu {
    pub url: String,
    pub response: bool,
    pub body: bool,
    pub map_local: bool,
}
impl Menu {
    pub fn for_exchange(e: &MitmExchange) -> Self {
        Self::from_parts(&e.url, e.pending, e.status, e.response_size)
    }
    pub fn for_summary(e: &MitmExchangeSummary) -> Self {
        Self::from_parts(&e.url, e.pending, e.status, e.response_size)
    }
    fn from_parts(url: &str, pending: bool, status: i64, size: i64) -> Self {
        Self {
            url: url.into(),
            response: status != 0,
            body: !pending && size > 0,
            map_local: !pending && status != 0,
        }
    }
}
pub struct Draft {
    pub section: &'static str,
    pub line: String,
    pub attachments: BTreeMap<String, Arc<Vec<u8>>>,
}
pub fn prepare(
    kind: &str,
    e: &MitmExchange,
    response: Option<&MitmBody>,
    names: &BTreeSet<String>,
) -> Result<Draft> {
    if kind == "reject" {
        return Ok(Draft {
            section: "URL Rewrite",
            line: links::reject_line(if e.original_url.is_empty() {
                &e.url
            } else {
                &e.original_url
            }),
            attachments: BTreeMap::new(),
        });
    }
    if kind != "map-local" {
        bail!("未知的交换记录规则类型");
    }
    if !Menu::for_exchange(e).map_local {
        bail!("响应尚未完成，不能添加 map-local 规则");
    }
    let bytes = response
        .filter(|b| e.response_size > 0 && !b.truncated && b.encoding.is_empty())
        .map(|b| base64::decode(&b.data))
        .unwrap_or_default();
    if bytes.len() > super::modules::MAX_RESOURCE_SIZE {
        bail!("响应附件超过 16 MiB");
    }
    let name = (!bytes.is_empty()).then(|| links::attachment_name(&e.url, names));
    let line = links::map_local_line(
        &e.url,
        name.as_deref(),
        e.status,
        &body::header_value(&e.response_header, "Content-Type"),
    );
    Ok(Draft {
        section: "Map Local",
        line,
        attachments: name
            .into_iter()
            .map(|n| (n, Arc::new(bytes.clone())))
            .collect(),
    })
}

#[cfg(test)]
#[path = "exchange_rule_tests.rs"]
mod tests;
