use super::*;

#[test]
fn serialize_and_parse_tunnel_request() {
    let req = TunnelRequest {
        msg_type: "request".to_string(),
        request_id: "abc-123".to_string(),
        service: "my-service".to_string(),
        method: "POST".to_string(),
        path: "api/test".to_string(),
        query: HashMap::from([("foo".to_string(), "bar".to_string())]),
        headers: HashMap::from([("Content-Type".to_string(), "application/json".to_string())]),
        body: Some("{\"data\":1}".to_string()),
        body_encoding: None,
        raw_path: Some("api/a%2Fb".to_string()),
        raw_query: Some("q=a%26b&x=1&x=2&flag".to_string()),
        header_pairs: None,
    };

    let json = serialize_request(&req);
    let parsed = parse_message(&json).unwrap();

    assert_eq!(parsed, Message::Request(req));
}

#[test]
fn serialize_and_parse_tunnel_response() {
    let resp = TunnelResponse {
        msg_type: "response".to_string(),
        request_id: "abc-123".to_string(),
        status: 200,
        headers: HashMap::from([("Content-Type".to_string(), "application/json".to_string())]),
        body: Some("ok".to_string()),
        body_encoding: None,
        header_pairs: None,
    };

    let json = serialize_response(&resp);
    let parsed = parse_message(&json).unwrap();

    assert_eq!(parsed, Message::Response(resp));
}

#[test]
fn serialize_and_parse_auth_message() {
    let auth = AuthMessage {
        msg_type: "auth".to_string(),
        token: "secret".to_string(),
        service: "my-service".to_string(),
    };

    let json = serde_json::to_string(&auth).unwrap();
    let parsed = parse_message(&json).unwrap();

    assert_eq!(parsed, Message::Auth(auth));
}

#[test]
fn serialize_and_parse_auth_ok() {
    let auth_ok = AuthOk {
        msg_type: "auth_ok".to_string(),
    };

    let json = serde_json::to_string(&auth_ok).unwrap();
    let parsed = parse_message(&json).unwrap();

    assert_eq!(parsed, Message::AuthOk(auth_ok));
}

#[test]
fn serialize_and_parse_auth_error() {
    let auth_err = AuthError {
        msg_type: "auth_error".to_string(),
        message: "invalid token".to_string(),
    };

    let json = serde_json::to_string(&auth_err).unwrap();
    let parsed = parse_message(&json).unwrap();

    assert_eq!(parsed, Message::AuthError(auth_err));
}

#[test]
fn parse_invalid_json() {
    let result = parse_message("not json");
    assert!(result.is_err());
    assert!(result.unwrap_err().contains("invalid JSON"));
}

#[test]
fn parse_missing_type_field() {
    let result = parse_message(r#"{"foo": "bar"}"#);
    assert!(result.is_err());
    assert!(result.unwrap_err().contains("missing 'type' field"));
}

#[test]
fn parse_unknown_type() {
    let result = parse_message(r#"{"type": "unknown"}"#);
    assert!(result.is_err());
    assert!(result.unwrap_err().contains("unknown message type"));
}

#[test]
fn parse_request_with_missing_fields() {
    let result = parse_message(r#"{"type": "request"}"#);
    assert!(result.is_err());
    assert!(result.unwrap_err().contains("invalid request message"));
}

#[test]
fn parse_response_with_defaults() {
    let json = r#"{"type": "response", "request_id": "abc", "status": 200}"#;
    let parsed = parse_message(json).unwrap();

    if let Message::Response(resp) = parsed {
        assert_eq!(resp.request_id, "abc");
        assert_eq!(resp.status, 200);
        assert!(resp.headers.is_empty());
        assert!(resp.body.is_none());
        assert!(resp.body_encoding.is_none());
    } else {
        panic!("expected Response");
    }
}

#[test]
fn build_tunnel_request_generates_unique_ids() {
    let incoming = IncomingRequest {
        service: "my-service".to_string(),
        method: "GET".to_string(),
        path: "test".to_string(),
        query: HashMap::new(),
        headers: HashMap::new(),
        body: None,
        body_encoding: None,
        raw_path: None,
        raw_query: None,
        header_pairs: None,
    };

    let req1 = build_tunnel_request(&incoming);
    let req2 = build_tunnel_request(&incoming);

    assert_ne!(req1.request_id, req2.request_id);
    assert_eq!(req1.msg_type, "request");
    assert_eq!(req1.service, "my-service");
}

#[test]
fn error_response_builds_correctly() {
    let resp = error_response("abc-123", 502, "tunnel offline");

    assert_eq!(resp.request_id, "abc-123");
    assert_eq!(resp.status, 502);
    assert_eq!(resp.msg_type, "response");
    assert!(resp.body.as_ref().unwrap().contains("tunnel offline"));
}

#[test]
fn response_with_base64_body_encoding() {
    let json = r#"{
        "type": "response",
        "request_id": "abc",
        "status": 200,
        "body": "SGVsbG8gV29ybGQ=",
        "body_encoding": "base64"
    }"#;

    let parsed = parse_message(json).unwrap();

    if let Message::Response(resp) = parsed {
        assert_eq!(resp.body_encoding.as_deref(), Some("base64"));
        assert_eq!(resp.body.as_deref(), Some("SGVsbG8gV29ybGQ="));
    } else {
        panic!("expected Response");
    }
}

#[test]
fn request_id_of_reads_only_request_messages() {
    let req = build_tunnel_request(&IncomingRequest {
        service: "svc".to_string(),
        method: "POST".to_string(),
        path: "x".to_string(),
        query: HashMap::new(),
        headers: HashMap::new(),
        body: Some("body".to_string()),
        body_encoding: None,
        raw_path: None,
        raw_query: None,
        header_pairs: None,
    });
    assert_eq!(
        request_id_of(&serialize_request(&req)),
        Some(req.request_id.clone())
    );
    let resp = error_response(&req.request_id, 504, "timeout");
    assert_eq!(request_id_of(&serialize_response(&resp)), None);
    assert_eq!(request_id_of(r#"{"type":"auth_ok"}"#), None);
    assert_eq!(request_id_of("not json"), None);
}

// --- request body encoding ---

#[test]
fn request_without_body_encoding_parses_as_none() {
    let raw = r#"{"type":"request","request_id":"r1","service":"s","method":"POST","path":"p","body":"hi"}"#;
    let Message::Request(req) = parse_message(raw).unwrap() else {
        panic!("expected Request");
    };
    assert_eq!(req.body.as_deref(), Some("hi"));
    assert_eq!(req.body_encoding, None);
}

#[test]
fn request_without_body_encoding_serializes_without_the_field() {
    let req = build_tunnel_request(&incoming_with_body(Some("hi"), None));
    let value: serde_json::Value = serde_json::from_str(&serialize_request(&req)).unwrap();
    assert!(value.get("body_encoding").is_none(), "{value}");
}

#[test]
fn build_tunnel_request_carries_body_encoding_and_round_trips() {
    let req = build_tunnel_request(&incoming_with_body(Some("//4A"), Some("base64")));
    assert_eq!(req.body_encoding.as_deref(), Some("base64"));
    let parsed = parse_message(&serialize_request(&req)).unwrap();
    assert_eq!(parsed, Message::Request(req));
}

#[test]
fn encode_body_of_empty_bytes_is_no_body() {
    assert_eq!(encode_body(b""), (None, None));
}

#[test]
fn encode_body_of_utf8_is_the_text() {
    assert_eq!(
        encode_body("héllo".as_bytes()),
        (Some("héllo".to_string()), None)
    );
}

#[test]
fn encode_body_of_non_utf8_is_base64() {
    assert_eq!(
        encode_body(&[0xff, 0xfe, 0x00]),
        (Some("//4A".to_string()), Some("base64".to_string()))
    );
}

#[test]
fn decode_body_reverses_encode_body() {
    let samples: [&[u8]; 4] = [
        b"plain text",
        "héllo".as_bytes(),
        &[0xff, 0xfe, 0x00],
        &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a],
    ];
    for bytes in samples {
        let (body, encoding) = encode_body(bytes);
        let decoded = body.map(|b| decode_body(&b, encoding.as_deref()));
        assert_eq!(decoded.as_deref(), Some(bytes), "{bytes:?}");
    }
}

#[test]
fn decode_body_of_invalid_base64_is_the_raw_text() {
    assert_eq!(decode_body("not base64!", Some("base64")), b"not base64!");
}

fn incoming_with_body(body: Option<&str>, encoding: Option<&str>) -> IncomingRequest {
    IncomingRequest {
        service: "svc".to_string(),
        method: "POST".to_string(),
        path: "x".to_string(),
        query: HashMap::new(),
        headers: HashMap::new(),
        body: body.map(str::to_string),
        body_encoding: encoding.map(str::to_string),
        raw_path: None,
        raw_query: None,
        header_pairs: None,
    }
}

// --- raw request target ---

#[test]
fn build_tunnel_request_carries_the_raw_path_and_query() {
    let req = build_tunnel_request(&IncomingRequest {
        raw_path: Some("files/a%2Fb".to_string()),
        raw_query: Some("q=a%26b&flag".to_string()),
        ..incoming_with_body(None, None)
    });

    assert_eq!(
        (req.raw_path.as_deref(), req.raw_query.as_deref()),
        (Some("files/a%2Fb"), Some("q=a%26b&flag"))
    );
}

#[test]
fn request_without_raw_fields_parses_as_none() {
    let raw = r#"{"type":"request","request_id":"r1","service":"s","method":"GET","path":"p","query":{"a":"1"}}"#;
    let Message::Request(req) = parse_message(raw).unwrap() else {
        panic!("expected Request");
    };

    assert_eq!((req.raw_path, req.raw_query), (None, None));
}

#[test]
fn raw_fields_are_left_out_of_the_json_when_none() {
    let req = build_tunnel_request(&incoming_with_body(None, None));

    let json = serialize_request(&req);

    assert!(!json.contains("raw_path"), "{json}");
    assert!(!json.contains("raw_query"), "{json}");
}

#[test]
fn raw_fields_and_the_decoded_fallback_travel_together() {
    let req = build_tunnel_request(&IncomingRequest {
        path: "files/a/b".to_string(),
        query: HashMap::from([("q".to_string(), "a&b".to_string())]),
        raw_path: Some("files/a%2Fb".to_string()),
        raw_query: Some("q=a%26b".to_string()),
        ..incoming_with_body(None, None)
    });

    let value: serde_json::Value = serde_json::from_str(&serialize_request(&req)).unwrap();

    assert_eq!(value["raw_path"], "files/a%2Fb");
    assert_eq!(value["raw_query"], "q=a%26b");
    assert_eq!(value["path"], "files/a/b");
    assert_eq!(value["query"]["q"], "a&b");
}

// --- header pairs ---

fn pairs(list: &[(&str, &[u8])]) -> Vec<HeaderPair> {
    list.iter().map(|(n, v)| HeaderPair::new(*n, *v)).collect()
}

#[test]
fn a_header_pair_with_a_utf8_value_is_a_name_and_text() {
    let json = serde_json::to_string(&HeaderPair::new("X-Name", "José")).unwrap();
    assert_eq!(json, r#"["X-Name","José"]"#);
}

#[test]
fn a_header_pair_with_a_non_utf8_value_is_base64_with_a_marker() {
    let json = serde_json::to_string(&HeaderPair::new("x-raw", vec![0xe9, b'A'])).unwrap();
    assert_eq!(json, r#"["x-raw","6UE=","base64"]"#);
}

#[test]
fn header_pairs_round_trip_with_repeats_order_case_and_bytes() {
    let req = build_tunnel_request(&IncomingRequest {
        header_pairs: Some(pairs(&[
            ("Cookie", b"a=1"),
            ("X-Multi", b"one"),
            ("cookie", b"b=2"),
            ("X-Multi", b"two"),
            ("X-Latin1", &[0x4a, 0x6f, 0x73, 0xe9]),
        ])),
        ..incoming_with_body(None, None)
    });

    let parsed = parse_message(&serialize_request(&req)).unwrap();

    assert_eq!(parsed, Message::Request(req.clone()));
    assert_eq!(req.header_pairs.map(|p| p.len()), Some(5));
}

/// The response message holding `pairs_json` as its `header_pairs`.
fn response_with_pairs(pairs_json: &str) -> String {
    format!(r#"{{"type":"response","request_id":"r","status":200,"header_pairs":{pairs_json}}}"#)
}

#[test]
fn a_header_pair_with_an_unknown_encoding_is_refused() {
    assert!(parse_message(&response_with_pairs(r#"[["a","YQ==","gzip"]]"#)).is_err());
}

#[test]
fn a_header_pair_with_the_wrong_number_of_elements_is_refused() {
    for pairs_json in [r#"[["a"]]"#, r#"[[]]"#, r#"[["a","b","base64","x"]]"#] {
        assert!(
            parse_message(&response_with_pairs(pairs_json)).is_err(),
            "{pairs_json}"
        );
    }
}

#[test]
fn a_header_pair_with_invalid_base64_is_refused() {
    assert!(parse_message(&response_with_pairs(r#"[["a","not base64!","base64"]]"#)).is_err());
}

#[test]
fn an_empty_pair_list_travels_and_is_not_the_same_as_none() {
    // Every header given is hop-by-hop, so none is left to forward.
    let req = build_tunnel_request(&IncomingRequest {
        header_pairs: Some(pairs(&[("Connection", b"close"), ("TE", b"trailers")])),
        ..incoming_with_body(None, None)
    });
    let json = serialize_request(&req);
    let parsed = parse_message(&json).unwrap();
    let response = parse_message(&response_with_pairs("[]")).unwrap();

    assert_eq!(req.header_pairs, Some(vec![]));
    assert!(json.contains(r#""header_pairs":[]"#), "{json}");
    assert_eq!(parsed, Message::Request(req));
    let Message::Response(response) = response else {
        panic!("expected a response");
    };
    assert_eq!(response.header_pairs, Some(vec![]));
}

#[test]
fn messages_without_header_pairs_parse_with_none() {
    let request = r#"{"type":"request","request_id":"r1","service":"s","method":"GET","path":"p","headers":{"a":"1"}}"#;
    let response = r#"{"type":"response","request_id":"r1","status":200,"headers":{"a":"1"}}"#;
    let pairs_of = |raw: &str| match parse_message(raw) {
        Ok(Message::Request(req)) => Some(req.header_pairs),
        Ok(Message::Response(resp)) => Some(resp.header_pairs),
        _ => None,
    };
    assert_eq!(
        (pairs_of(request), pairs_of(response)),
        (Some(None), Some(None))
    );
}

#[test]
fn header_pairs_are_left_out_of_the_json_when_none() {
    let req = serialize_request(&build_tunnel_request(&incoming_with_body(None, None)));
    let resp = serialize_response(&error_response("r", 502, "x"));
    assert!(!req.contains("header_pairs"), "{req}");
    assert!(!resp.contains("header_pairs"), "{resp}");
}

#[test]
fn build_tunnel_request_carries_header_pairs_as_given() {
    let given = pairs(&[
        ("Cookie", b"a=1"),
        ("X-Multi", b"one"),
        ("cookie", b"b=2"),
        ("X-Multi", b"two"),
        ("Content-Length", b"0"),
    ]);
    let req = build_tunnel_request(&IncomingRequest {
        header_pairs: Some(given.clone()),
        ..incoming_with_body(None, None)
    });
    assert_eq!(req.header_pairs, Some(given));
}

#[test]
fn build_tunnel_request_drops_hop_by_hop_headers_and_host() {
    let req = build_tunnel_request(&IncomingRequest {
        header_pairs: Some(pairs(&[
            ("Host", b"app.example.com"),
            ("Connection", b"keep-alive, X-Hop"),
            ("X-Hop", b"named in Connection"),
            ("Keep-Alive", b"timeout=5"),
            ("Proxy-Connection", b"keep-alive"),
            ("Proxy-Authorization", b"Basic x"),
            ("Proxy-Authenticate", b"Basic"),
            ("TE", b"trailers"),
            ("Trailer", b"X-T"),
            ("Transfer-Encoding", b"chunked"),
            ("Content-Length", b"5"),
            ("Upgrade", b"websocket"),
            ("X-Kept", b"1"),
        ])),
        ..incoming_with_body(None, None)
    });
    assert_eq!(req.header_pairs, Some(pairs(&[("X-Kept", b"1")])));
}

#[test]
fn without_hop_by_hop_ignores_case_and_keeps_content_length_alone() {
    let kept = without_hop_by_hop(&pairs(&[
        ("CONNECTION", b"X-FOO"),
        ("x-foo", b"dropped"),
        ("Content-Length", b"0"),
        ("Set-Cookie", b"a=1"),
        ("Set-Cookie", b"b=2"),
    ]));
    assert_eq!(
        kept,
        pairs(&[
            ("Content-Length", b"0"),
            ("Set-Cookie", b"a=1"),
            ("Set-Cookie", b"b=2"),
        ])
    );
}

#[test]
fn error_response_body_is_valid_json_whatever_the_message() {
    let message = r#"local service error: "quoted" \ back	tab"#;
    let resp = error_response("r", 502, message);
    let body = serde_json::from_str::<serde_json::Value>(resp.body.as_deref().unwrap()).ok();
    assert_eq!(body, Some(serde_json::json!({ "error": message })));
}

#[test]
fn debug_output_of_an_auth_message_hides_the_token() {
    let auth = AuthMessage {
        msg_type: "auth".to_string(),
        token: "t0k3n-value".to_string(),
        service: "svc".to_string(),
    };
    for printed in [format!("{auth:?}"), format!("{:?}", Message::Auth(auth))] {
        assert!(!printed.contains("t0k3n-value"), "{printed}");
        for shown in [
            "msg_type: \"auth\"",
            "token: \"<redacted>\"",
            "service: \"svc\"",
        ] {
            assert!(printed.contains(shown), "{shown:?} missing from {printed}");
        }
    }
}
