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
