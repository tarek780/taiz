//! Real live TLS 1.2/1.3, mTLS, certificate rotation, and HTTP/3 (`quinn` + `h3` + `h3-quinn`)
//! interoperability & upstream forwarding tests (`WP-010` Tasks 2 & 3).

#![cfg(all(feature = "tls-rustls", feature = "http3-quinn"))]

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use taiz_network::http3::Http3Config;
use taiz_network::http3::Http3Provider;
use taiz_network::http3_quinn::{
    Http3InboundRequest, Http3InboundResponse, Http3RequestHandler, QuinnH3Provider, QuinnH3Server,
    http3_client_get,
};
use taiz_network::tls::{CertificateMetadata, RedactedPrivateKey, TlsMaterial, TlsPolicy};
use taiz_network::tls_rustls::{RustlsAcceptorHandle, https_get_once, spawn_https_server};

fn run_openssl(args: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
    let out = Command::new("openssl").args(args).output()?;
    if !out.status.success() {
        return Err(format!(
            "openssl {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        )
        .into());
    }
    Ok(())
}

struct EphemeralPki {
    dir: std::path::PathBuf,
    ca_pem: Vec<u8>,
    server_mat: TlsMaterial,
    server_rotated_mat: TlsMaterial,
    client_mat: TlsMaterial,
}

impl EphemeralPki {
    fn generate(tag: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let dir = std::env::temp_dir().join(format!("taiz-pki-{tag}-{stamp}"));
        fs::create_dir_all(&dir)?;

        let ca_key = dir.join("ca.key");
        let ca_crt = dir.join("ca.crt");
        let ext = dir.join("san.ext");
        fs::write(&ext, "subjectAltName=DNS:localhost,IP:127.0.0.1\n")?;

        run_openssl(&[
            "req",
            "-x509",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:prime256v1",
            "-nodes",
            "-keyout",
            str_p(&ca_key)?,
            "-out",
            str_p(&ca_crt)?,
            "-days",
            "1",
            "-subj",
            "/CN=TaizTestCA",
        ])?;

        let ca_pem = fs::read(&ca_crt)?;
        let server_mat = issue_leaf(
            &dir,
            "srv1",
            "localhost",
            &ca_crt,
            &ca_key,
            &ext,
            &ca_pem,
            "sha256:srv1",
        )?;
        let server_rotated_mat = issue_leaf(
            &dir,
            "srv2",
            "localhost",
            &ca_crt,
            &ca_key,
            &ext,
            &ca_pem,
            "sha256:srv2",
        )?;
        let client_mat = issue_leaf(
            &dir,
            "cli1",
            "taiz-client",
            &ca_crt,
            &ca_key,
            &ext,
            &ca_pem,
            "sha256:cli1",
        )?;

        Ok(Self {
            dir,
            ca_pem,
            server_mat,
            server_rotated_mat,
            client_mat,
        })
    }
}

impl Drop for EphemeralPki {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn str_p(p: &Path) -> Result<&str, Box<dyn std::error::Error>> {
    p.to_str().ok_or_else(|| "non-utf8 path".into())
}

#[allow(clippy::too_many_arguments)]
fn issue_leaf(
    dir: &Path,
    name: &str,
    cn: &str,
    ca_crt: &Path,
    ca_key: &Path,
    ext: &Path,
    ca_pem: &[u8],
    fingerprint: &str,
) -> Result<TlsMaterial, Box<dyn std::error::Error>> {
    let key = dir.join(format!("{name}.key"));
    let csr = dir.join(format!("{name}.csr"));
    let crt = dir.join(format!("{name}.crt"));

    run_openssl(&[
        "req",
        "-newkey",
        "ec",
        "-pkeyopt",
        "ec_paramgen_curve:prime256v1",
        "-nodes",
        "-keyout",
        str_p(&key)?,
        "-out",
        str_p(&csr)?,
        "-subj",
        &format!("/CN={cn}"),
    ])?;
    run_openssl(&[
        "x509",
        "-req",
        "-in",
        str_p(&csr)?,
        "-CA",
        str_p(ca_crt)?,
        "-CAkey",
        str_p(ca_key)?,
        "-CAcreateserial",
        "-out",
        str_p(&crt)?,
        "-days",
        "1",
        "-extfile",
        str_p(ext)?,
    ])?;

    Ok(TlsMaterial {
        cert_chain_pem: Arc::from(fs::read(&crt)?.into_boxed_slice()),
        private_key: RedactedPrivateKey::try_new(fs::read(&key)?.into_boxed_slice())?,
        custom_ca_pem: Some(Arc::from(ca_pem.to_vec().into_boxed_slice())),
        metadata: CertificateMetadata {
            fingerprint: Arc::from(fingerprint),
            dns_names: vec![Arc::from(cn)],
            expires_at: SystemTime::now() + Duration::from_secs(3600),
        },
    })
}

struct ForwardingH3Handler {
    upstream_addr: std::net::SocketAddr,
}

impl Http3RequestHandler for ForwardingH3Handler {
    fn handle(&self, req: Http3InboundRequest) -> Http3InboundResponse {
        let Ok(mut tcp) = TcpStream::connect_timeout(&self.upstream_addr, Duration::from_secs(2))
        else {
            return Http3InboundResponse {
                status: 502,
                body: b"upstream connect failed".to_vec(),
            };
        };
        let _ = tcp.set_read_timeout(Some(Duration::from_secs(2)));
        let path = if req.uri.starts_with("http") {
            req.uri
                .find("://")
                .and_then(|i| req.uri[i + 3..].find('/').map(|j| &req.uri[i + 3 + j..]))
                .unwrap_or("/")
        } else {
            req.uri.as_str()
        };
        let wire = format!(
            "{} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            req.method
        );
        if tcp.write_all(wire.as_bytes()).is_err() {
            return Http3InboundResponse {
                status: 502,
                body: b"upstream write failed".to_vec(),
            };
        }
        let mut resp = Vec::new();
        let _ = tcp.read_to_end(&mut resp);
        let text = String::from_utf8_lossy(&resp);
        let body = text
            .split_once("\r\n\r\n")
            .map_or("", |(_, b)| b)
            .as_bytes()
            .to_vec();
        Http3InboundResponse { status: 200, body }
    }
}

#[test]
fn real_https_mtls_validation_rejection_and_cert_rotation() -> Result<(), Box<dyn std::error::Error>>
{
    let pki = EphemeralPki::generate("tls")?;
    let server_policy = TlsPolicy {
        require_client_cert: true,
        ..TlsPolicy::default()
    };
    let acceptor = RustlsAcceptorHandle::try_new(&server_policy, &pki.server_mat)?;
    let (addr, stop, join) =
        spawn_https_server("127.0.0.1:0".parse()?, acceptor.clone(), "tls-mtls-ok")?;

    let client_policy = TlsPolicy::default();

    // 1. Valid mTLS succeeds.
    let ok = https_get_once(
        addr,
        "localhost",
        "/hello",
        &client_policy,
        Some(&pki.ca_pem),
        Some(&pki.client_mat),
    )?;
    assert!(
        ok.contains("200 OK") && ok.contains("tls-mtls-ok"),
        "unexpected: {ok}"
    );

    // 2. Missing CA trust rejects untrusted server cert.
    assert!(
        https_get_once(
            addr,
            "localhost",
            "/hello",
            &client_policy,
            None,
            Some(&pki.client_mat)
        )
        .is_err()
    );

    // 3. Missing client certificate is rejected by mTLS server.
    assert!(
        https_get_once(
            addr,
            "localhost",
            "/hello",
            &client_policy,
            Some(&pki.ca_pem),
            None
        )
        .is_err()
    );

    // 4. Zero-downtime certificate rotation succeeds and serves subsequent handshakes.
    acceptor.rotate(&pki.server_rotated_mat)?;
    let after_rot = https_get_once(
        addr,
        "localhost",
        "/after-rotate",
        &client_policy,
        Some(&pki.ca_pem),
        Some(&pki.client_mat),
    )?;
    assert!(after_rot.contains("200 OK") && after_rot.contains("tls-mtls-ok"));

    stop.store(true, std::sync::atomic::Ordering::Release);
    let _ = join.join();
    Ok(())
}

#[test]
fn real_http3_inbound_to_http11_upstream_interop_and_shutdown()
-> Result<(), Box<dyn std::error::Error>> {
    let pki = EphemeralPki::generate("h3")?;

    // Start real HTTP/1.1 upstream server.
    let upstream = TcpListener::bind("127.0.0.1:0")?;
    let upstream_addr = upstream.local_addr()?;
    let srv_thread = thread::spawn(move || {
        if let Ok((mut stream, _)) = upstream.accept() {
            let mut buf = [0_u8; 512];
            let _ = stream.read(&mut buf);
            let resp =
                "HTTP/1.1 200 OK\r\nContent-Length: 14\r\nConnection: close\r\n\r\nhello-from-h1!";
            let _ = stream.write_all(resp.as_bytes());
        }
    });

    // Validate provider capability matrix (inbound = true, outbound = false).
    let provider = QuinnH3Provider::new();
    assert!(provider.capabilities().inbound_supported);
    assert!(!provider.capabilities().outbound_supported);
    assert!(!provider.capabilities().zero_rtt_supported);

    // Start real Quinn + h3 inbound HTTP/3 listener.
    let cfg = Http3Config::inbound_default("127.0.0.1:0".parse()?);
    let h3_server = QuinnH3Server::start(
        &cfg,
        &pki.server_mat,
        Arc::new(ForwardingH3Handler { upstream_addr }),
    )?;
    let h3_addr = h3_server.local_addr();

    // Independent HTTP/3 client verifies TLS 1.3 + ALPN h3 + HTTP/3 -> HTTP/1.1 forwarding.
    let (status, body) = http3_client_get(h3_addr, "localhost", "/interop", &pki.ca_pem)?;
    assert_eq!(status, 200);
    assert_eq!(body, "hello-from-h1!");

    assert!(h3_server.shutdown());
    let _ = srv_thread.join();
    Ok(())
}
