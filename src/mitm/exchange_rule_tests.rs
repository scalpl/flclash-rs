use super::*;

fn exchange() -> MitmExchange {
    MitmExchange {
        id: 1,
        start: String::new(),
        pending: false,
        duration: 0,
        ttfb: 0,
        method: "GET".into(),
        url: "https://example.invalid/reply.bin?token=fixture".into(),
        original_url: "https://original.invalid/api?private=fixture".into(),
        proto: "HTTP/1.1".into(),
        status: 201,
        reason: String::new(),
        request_size: 0,
        response_size: 4,
        error: String::new(),
        connection: String::new(),
        connection_id: None,
        request_header: BTreeMap::new(),
        response_header: BTreeMap::from([(
            "content-type".into(),
            vec!["application/octet-stream".into()],
        )]),
        actions: vec![],
        route: None,
        app: None,
    }
}
#[test]
fn menu_matches_original_pending_status_and_size_conditions() {
    let mut e = exchange();
    for (pending, status, size, response, body, map_local) in [
        (false, 201, 4, true, true, true),
        (true, 200, 4, true, false, false),
        (false, 0, 0, false, false, false),
        (false, 204, 0, true, false, true),
    ] {
        e.pending = pending;
        e.status = status;
        e.response_size = size;
        let m = Menu::for_exchange(&e);
        let summary = serde_json::from_value(serde_json::to_value(&e).unwrap()).unwrap();
        let from_row = Menu::for_summary(&summary);
        assert_eq!(
            (
                &from_row.url,
                from_row.response,
                from_row.body,
                from_row.map_local
            ),
            (&m.url, m.response, m.body, m.map_local)
        );
        assert_eq!(
            (m.response, m.body, m.map_local),
            (response, body, map_local)
        );
    }
}
#[test]
fn rule_drafts_use_original_reject_url_and_only_complete_decoded_response_attachments() {
    let e = exchange();
    let reject = prepare("reject", &e, None, &BTreeSet::new()).unwrap();
    assert!(reject.line.contains("original\\.invalid/api"));
    assert!(!reject.line.contains("private=fixture"));
    let body = MitmBody {
        data: base64::encode(&[0, 255, 17, 18]),
        ..Default::default()
    };
    let draft = prepare(
        "map-local",
        &e,
        Some(&body),
        &BTreeSet::from(["reply.bin".into()]),
    )
    .unwrap();
    assert_eq!(
        draft.attachments["reply-2.bin"].as_slice(),
        &[0, 255, 17, 18]
    );
    assert!(draft.line.contains("status-code=201"));
    assert!(draft.line.contains("Content-Type:application/octet-stream"));
    for bad in [
        MitmBody {
            truncated: true,
            ..body.clone()
        },
        MitmBody {
            encoding: "br".into(),
            ..body.clone()
        },
        MitmBody::default(),
    ] {
        let empty = prepare("map-local", &e, Some(&bad), &BTreeSet::new()).unwrap();
        assert!(empty.attachments.is_empty());
        assert!(empty.line.contains("data-type=text"));
    }
    let mut pending = e;
    pending.pending = true;
    assert!(prepare("map-local", &pending, Some(&body), &BTreeSet::new()).is_err());
}
