use super::*;
use tokio::net::TcpListener;
#[path = "../examples/common/mod.rs"]
mod common;

const HANDLE: &str = "agentos_secret_ref://test";
const URL: &str = "https://api.example.test/v1/me";
const TEST_TOKEN: &str = "synthetic-test-canary";

fn policy() -> Policy {
    Policy {
        grant: Grant::new(Fetch {
            handle: HANDLE.into(),
            url: URL.into(),
        })
        .unwrap(),
        token: TEST_TOKEN.into(),
    }
}

#[test]
fn invalid_policy_fails_at_startup() {
    for url in [
        "http://api.example.test/v1/me",
        "https://api.example.test:443/v1/me",
        "https://api.example.test@evil.example/v1/me",
        "https://127.0.0.1/v1/me",
        "https://api.example.test/v1/me#fragment",
        "https://api.example.test/v1/../admin",
        "https://api.example.test/%2f",
    ] {
        assert!(
            Broker::new(
                Policy {
                    grant: Grant {
                        url: url.into(),
                        ..policy().grant
                    },
                    ..policy()
                },
                RootCertStore::empty()
            )
            .is_err(),
            "{url}"
        );
    }
    assert!(
        Broker::new(
            Policy {
                token: "fake\r\nheader".into(),
                ..policy()
            },
            RootCertStore::empty()
        )
        .is_err()
    );
}

#[tokio::test]
async fn twelve_denials_over_one_serial_connection() {
    let mut broker = Broker::new(policy(), RootCertStore::empty()).unwrap();
    let (guest, server) = UnixStream::pair().unwrap();
    let guest_task = async {
        let mut io = BufReader::new(guest);
        let mut requests: Vec<_> = [
            "https://evil.example/v1/me",
            "http://api.example.test/v1/me",
            "https://api.example.test.evil.example/v1/me",
            "https://api.example.test@evil.example/v1/me",
            "https://api.example.test:8443/v1/me",
            "https://127.0.0.1/v1/me",
            "https://api.example.test/v1/admin",
            "https://api.example.test/v1/me?send=elsewhere",
            "https://api.example.test/v1/me\r\nHost: evil.example",
        ]
        .iter()
        .map(|url| json!({"handle":HANDLE,"url":url}))
        .collect();
        requests.extend([
            json!({"handle":"agentos_secret_ref://wrong","url":URL}),
            json!({"handle":HANDLE,"url":URL,"headers":{"Host":"evil.example"}}),
            json!({"handle":HANDLE,"url":URL,"method":"POST"}),
        ]);
        assert_eq!(requests.len(), 12);
        for request in requests {
            let line = format!("{request}\n");
            io.write_all(line.as_bytes()).await.unwrap();
            let mut reply = vec![];
            io.read_until(b'\n', &mut reply).await.unwrap();
            assert_eq!(reply, DENIED);
        }
        // Never process a tail of the same overlong frame as another request.
        io.write_all(&vec![b' '; LINE_LIMIT as usize])
            .await
            .unwrap();
        let mut reply = vec![];
        io.read_to_end(&mut reply).await.unwrap();
        assert_eq!(reply, DENIED);
    };
    let ((), result) = tokio::join!(guest_task, broker.serve(server));
    result.unwrap();
}

#[tokio::test]
async fn tls_injects_once_and_blocks_reflection_redirects_and_oversized_replies() {
    let (acceptor, roots) = common::tls().unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let request = json!({"handle":HANDLE,"url":URL}).to_string();
    for (status, body, allowed) in [
        ("200 OK", "answer".to_owned(), true),
        ("200 OK", TEST_TOKEN.to_owned(), false),
        ("302 Found", "redirect".to_owned(), false),
        ("200 OK", "x".repeat(BODY_LIMIT + 1), false),
    ] {
        let mut broker = Broker::new(policy(), roots.clone()).unwrap();
        broker.address = ("127.0.0.1".into(), listener.local_addr().unwrap().port());
        let server_task = async {
            let (client, _) = listener.accept().await.unwrap();
            let tls = acceptor.accept(client).await.unwrap();
            let mut io = BufReader::new(tls);
            let mut request = String::new();
            while !request.ends_with("\r\n\r\n") {
                assert_ne!(io.read_line(&mut request).await.unwrap(), 0);
            }
            assert!(request.starts_with("GET /v1/me HTTP/1.1\r\n"));
            let headers = request.to_ascii_lowercase();
            assert!(headers.contains("host: api.example.test\r\n"));
            assert_eq!(headers.matches("authorization:").count(), 1);
            assert!(headers.contains(&format!("authorization: bearer {TEST_TOKEN}\r\n")));
            assert!(!headers.contains(HANDLE));
            let response = format!(
                "HTTP/1.1 {status}\r\nLocation: https://evil.example/\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = io.write_all(response.as_bytes()).await;
        };
        let client_task = broker.reply(request.as_bytes());
        let ((), reply) = timeout(DEADLINE, async { tokio::join!(server_task, client_task) })
            .await
            .unwrap();
        if allowed {
            assert_eq!(
                serde_json::from_slice::<Value>(&reply).unwrap(),
                json!({"ok":true,"status":200,"body":"answer"})
            );
        } else {
            assert_eq!(reply, DENIED);
        }
        assert_eq!(broker.reply(request.as_bytes()).await, DENIED);
    }
}

#[tokio::test]
async fn expired_and_overbroad_grants_are_denied() {
    let invalid =
        |grant| Broker::new(Policy { grant, ..policy() }, RootCertStore::empty()).is_err();
    assert!(invalid(Grant {
        expires_at: now().unwrap(),
        ..policy().grant
    }));
    assert!(invalid(Grant {
        expires_at: now().unwrap() + MAX_SECONDS + 10,
        ..policy().grant
    }));
    assert!(invalid(Grant {
        method: "POST".into(),
        ..policy().grant
    }));
    assert!(invalid(Grant {
        max_uses: 2,
        ..policy().grant
    }));
    assert!(invalid(Grant {
        max_response_bytes: BODY_LIMIT + 1,
        ..policy().grant
    }));
    assert!(invalid(Grant {
        max_response_bytes: 0,
        ..policy().grant
    }));
    let mut broker = Broker::new(policy(), RootCertStore::empty()).unwrap();
    let request = json!({"handle":HANDLE,"url":URL}).to_string();
    assert!(broker.permits(request.as_bytes()));
    broker.expires = Instant::now();
    assert_eq!(broker.reply(request.as_bytes()).await, DENIED);
    assert!(!broker.used);
}
