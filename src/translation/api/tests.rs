use super::*;

#[test]
fn free_services_and_legacy_settings() {
    let api = Settings::default();
    assert_eq!(api.selected(false), Provider::Qq);
    assert_eq!(api.selected(true), Provider::MyMemory);
    let mut api: Settings = serde_json::from_str(r#"{"provider":"youdao"}"#).unwrap();
    assert_eq!(api.selected(true), Provider::Youdao);
    api.provider = Some(Provider::Custom);
    assert_eq!(serde_json::from_value::<Settings>(serde_json::to_value(&api).unwrap()).unwrap(), api);
    assert!(parse_free(&json!({"code":201,"msg":"翻译失败"})).is_err());
    assert_eq!(parse_free(&json!({"code":200,"msg":"早上好"})).unwrap(), "早上好");
}

#[test]
fn custom_endpoint_and_credential_scope() {
    let mut cfg = Custom { url: "http://127.0.0.1:11434/v1/".into(), ..Default::default() };
    assert!(cfg.endpoint().is_err());
    cfg.model = "local".into();
    let url = cfg.endpoint().unwrap();
    assert_eq!(url.as_str(), "http://127.0.0.1:11434/v1/chat/completions");
    let name = cfg.credential();
    cfg.url = "https://example.org/v1/chat/completions".into();
    assert_ne!(name, cfg.credential());
    assert_eq!(cfg.endpoint().unwrap().as_str(), cfg.url);
    let name = cfg.credential();
    cfg.protocol = Protocol::Libre;
    assert_ne!(name, cfg.credential());
    for url in ["http://localhost.example.com", "https://x:y@example.org", "https://example.org?key=secret", "file:///test"] {
        cfg.url = url.into();
        assert!(cfg.endpoint().is_err());
    }
}

#[test]
fn custom_protocols_post_and_read_local_replies() {
    use std::{net::TcpListener, io::{BufReader,BufRead,Read,Write}};
    for (protocol, path, reply) in [
        (Protocol::Chat, "/v1/chat/completions", json!({"choices":[{"message":{"content":"早上好"}}]})),
        (Protocol::Libre, "/translate", json!({"translatedText":"早上好"})),
        (Protocol::Json, "/", json!({"translation":"早上好"})),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let cfg = Custom { url:format!("http://{}",listener.local_addr().unwrap()), protocol, model:"test".into(), has_key:false };
        let handle = std::thread::spawn(move || {
            let (mut stream,_) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let mut input = BufReader::new(&stream);
            let mut head = String::new();
            while !head.ends_with("\r\n\r\n") { assert!(input.read_line(&mut head).unwrap()>0); }
            assert!(head.starts_with(&format!("POST {path} ")));
            let headers = head.to_ascii_lowercase();
            let len = headers.lines().find_map(|l| l.strip_prefix("content-length:")).unwrap().trim().parse::<usize>().unwrap();
            let mut buf = vec![0;len];
            input.read_exact(&mut buf).unwrap();
            let body:Value = serde_json::from_slice(&buf).unwrap();
            assert_eq!(headers.contains("authorization: bearer dummy"), protocol != Protocol::Libre);
            match protocol {
                Protocol::Chat => {assert_eq!(body["messages"][1]["content"], "Good morning"); assert_eq!(body["model"],"test");}
                Protocol::Libre => {assert_eq!(body["q"], "Good morning"); assert_eq!(body["api_key"], "dummy");}
                Protocol::Json => assert_eq!(body, json!({"text":"Good morning","source":"en","target":"zh"})),
            }
            let body = reply.to_string();
            write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).unwrap();
        });
        let result = cfg.send("en","zh","Good morning",Some("dummy")).unwrap();
        handle.join().unwrap();
        assert_eq!(result, "早上好");
        assert!(protocol.parse(&json!({"error":"unknown"})).is_err());
    }
}

#[test]
#[ignore = "sends a fixed sample to public translation providers"]
fn live_free_services() {
    let mut failed = Vec::new();
    for provider in [Provider::Qq, Provider::Youdao, Provider::Sixty, Provider::DuckDuckGo, Provider::Yandex] {
        let result = free(provider,"en","zh","Good morning");
        println!("{provider:?} {result:?}");
        if !result.is_ok_and(|s| s.chars().any(|c| matches!(c,'\u{3400}'..='\u{9fff}'))) {
            failed.push(provider);
        }
    }
    assert!(failed.is_empty(), "{failed:?}");
}

#[test]
fn public_apis_validate_target_and_keep_queries_intact() {
    let sample = "例子 & #1?+\n👋";
    for provider in [Provider::Sixty, Provider::DuckDuckGo] {
        let url = public_url(provider, "zh", "ja", sample);
        let query = url.query_pairs().collect::<std::collections::HashMap<_,_>>();
        assert_eq!(query["text"], sample);
        assert_eq!(query["to"], "ja");
        assert_eq!(query["from"], if provider==Provider::Sixty {"zh-CHS"} else {"zh"});
    }
    for (kind, reply) in [
        (Provider::Sixty, json!({"code":200,"data":{"target":{"type":"zh-CHS","text":"早上好"}}})),
        (Provider::DuckDuckGo, json!({"target_language":"zh","translated-text":"早上好"})),
        (Provider::Yandex, json!([{"to":"zh","text":"早上好"}])),
    ] {
        assert_eq!(parse_public(kind,"zh",&reply).unwrap(),"早上好");
        assert!(parse_public(kind,"ja",&reply).is_err());
        assert!(parse_public(kind,"zh",&json!({"error":"rate limit"})).is_err());
        assert!(parse_public(kind,"zh",&json!([])).is_err());
    }
}
