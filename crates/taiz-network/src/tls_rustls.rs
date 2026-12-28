//! Real `rustls` TLS 1.2/1.3 & mTLS implementation (`WP-010` Task 3).
//!
//! Keeps all `rustls` / `tokio-rustls` types private to this module; public APIs
//! accept only `taiz-network` types (`TlsPolicy`, `TlsMaterial`, `NetworkError`).

use std::io::BufReader;
use std::sync::{Arc, Mutex};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::server::WebPkiClientVerifier;
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, ServerConfig, SignatureScheme};
use rustls_pemfile::{certs, private_key};

use crate::errors::NetworkError;
use crate::tls::{RedactedPrivateKey, TlsMaterial, TlsPolicy, TlsVersion};

/// Loads PEM-encoded certificates into `rustls` DER certificates.
pub(crate) fn load_certs_pem(pem: &[u8]) -> Result<Vec<CertificateDer<'static>>, NetworkError> {
    let mut reader = BufReader::new(pem);
    let list: Vec<CertificateDer<'static>> = certs(&mut reader)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| NetworkError::TlsFailed {
            operation: "load_certs",
            reason: Arc::from(err.to_string()),
        })?;
    if list.is_empty() {
        return Err(NetworkError::TlsFailed {
            operation: "load_certs",
            reason: Arc::from("no PEM certificates found"),
        });
    }
    Ok(list)
}

/// Loads a single PEM-encoded private key from a [`RedactedPrivateKey`].
pub(crate) fn load_private_key_pem(
    key: &RedactedPrivateKey,
) -> Result<PrivateKeyDer<'static>, NetworkError> {
    let mut reader = BufReader::new(key.expose_for_adapter());
    private_key(&mut reader)
        .map_err(|err| NetworkError::TlsFailed {
            operation: "load_private_key",
            reason: Arc::from(err.to_string()),
        })?
        .ok_or_else(|| NetworkError::TlsFailed {
            operation: "load_private_key",
            reason: Arc::from("no supported PEM private key found"),
        })
}

/// Builds a `RootCertStore` from a PEM-encoded CA trust bundle.
pub(crate) fn build_root_store(ca_pem: &[u8]) -> Result<RootCertStore, NetworkError> {
    let mut store = RootCertStore::empty();
    let certs = load_certs_pem(ca_pem)?;
    for cert in certs {
        store.add(cert).map_err(|err| NetworkError::TlsFailed {
            operation: "load_ca",
            reason: Arc::from(err.to_string()),
        })?;
    }
    Ok(store)
}

/// Dynamic certificate resolver enabling atomic zero-downtime TLS certificate rotation.
#[derive(Debug, Clone)]
pub struct RotatingCertResolver {
    current: Arc<Mutex<Arc<CertifiedKey>>>,
}

impl RotatingCertResolver {
    /// Builds a resolver initialized from `material`.
    pub fn from_material(material: &TlsMaterial) -> Result<Self, NetworkError> {
        let ck = build_certified_key(material)?;
        Ok(Self {
            current: Arc::new(Mutex::new(Arc::new(ck))),
        })
    }

    /// Atomically swaps the active server certificate/key for all subsequent handshakes.
    pub fn rotate(&self, next: &TlsMaterial) -> Result<(), NetworkError> {
        let ck = Arc::new(build_certified_key(next)?);
        let mut guard = self
            .current
            .lock()
            .map_err(|_| NetworkError::InternalFailure {
                reason: Arc::from("rotating cert resolver lock poisoned"),
            })?;
        *guard = ck;
        tracing::info!(
            subsystem = "network",
            operation = "tls_rotate_active_cert",
            fingerprint = %next.metadata.fingerprint,
            "rotated active rustls CertifiedKey"
        );
        Ok(())
    }
}

impl ResolvesServerCert for RotatingCertResolver {
    fn resolve(&self, _client_hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        self.current.lock().ok().map(|g| Arc::clone(&*g))
    }
}

/// Returns the configured `rustls` `ring` crypto provider.
///
/// Kept intentionally on `ring` (`0.17.14`) to avoid introducing native CMake/aws-lc-sys
/// build toolchains in Linux-first offline builds; can migrate to `aws-lc-rs` when PQ curves
/// are explicitly required.
#[allow(deprecated)]
fn ring_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

fn build_certified_key(material: &TlsMaterial) -> Result<CertifiedKey, NetworkError> {
    let cert_chain = load_certs_pem(&material.cert_chain_pem)?;
    let key_der = load_private_key_pem(&material.private_key)?;
    let provider = ring_provider();
    let signing_key = provider
        .key_provider
        .load_private_key(key_der)
        .map_err(|err| NetworkError::TlsFailed {
            operation: "load_signing_key",
            reason: Arc::from(err.to_string()),
        })?;
    Ok(CertifiedKey::new(cert_chain, signing_key))
}

fn protocol_versions(policy: &TlsPolicy) -> Vec<&'static rustls::SupportedProtocolVersion> {
    match (policy.min_version, policy.max_version) {
        (TlsVersion::Tls13, TlsVersion::Tls13) => vec![&rustls::version::TLS13],
        _ => vec![&rustls::version::TLS13, &rustls::version::TLS12],
    }
}

/// Builds a `rustls::ServerConfig` enforcing `policy` (TLS versions, ALPN, mTLS client CA, rotation).
pub(crate) fn build_server_config(
    policy: &TlsPolicy,
    material: &TlsMaterial,
    resolver: Arc<RotatingCertResolver>,
) -> Result<ServerConfig, NetworkError> {
    policy.validate()?;
    let versions = protocol_versions(policy);
    let provider = Arc::new(ring_provider());

    let client_verifier: Arc<dyn ClientCertVerifier> = if policy.require_client_cert {
        let ca_pem = material.custom_ca_pem.as_deref().ok_or_else(|| {
            NetworkError::InvalidConfiguration {
                reason: Arc::from("mTLS requires custom_ca_pem for client verification"),
            }
        })?;
        let roots = Arc::new(build_root_store(ca_pem)?);
        WebPkiClientVerifier::builder_with_provider(roots, Arc::clone(&provider))
            .build()
            .map_err(|err| NetworkError::TlsFailed {
                operation: "build_client_verifier",
                reason: Arc::from(err.to_string()),
            })?
    } else {
        rustls::server::WebPkiClientVerifier::no_client_auth()
    };

    let mut cfg = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&versions)
        .map_err(|err| NetworkError::TlsFailed {
            operation: "tls_versions",
            reason: Arc::from(err.to_string()),
        })?
        .with_client_cert_verifier(client_verifier)
        .with_cert_resolver(resolver);

    cfg.alpn_protocols = policy
        .alpn_protocols
        .iter()
        .map(|p| p.as_bytes().to_vec())
        .collect();
    Ok(cfg)
}

/// Builds a `rustls::ClientConfig` for upstream HTTPS (with optional custom CA and client mTLS cert).
pub(crate) fn build_client_config(
    policy: &TlsPolicy,
    ca_pem: Option<&[u8]>,
    client_identity: Option<(&TlsMaterial, bool)>,
) -> Result<ClientConfig, NetworkError> {
    policy.validate()?;
    let versions = protocol_versions(policy);
    let provider = Arc::new(ring_provider());

    let builder = ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_protocol_versions(&versions)
        .map_err(|err| NetworkError::TlsFailed {
            operation: "tls_versions",
            reason: Arc::from(err.to_string()),
        })?;

    let wants_client = if !policy.verify_cert {
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(NoVerifyServerCert))
    } else {
        let roots = match ca_pem {
            Some(pem) => build_root_store(pem)?,
            None => RootCertStore::empty(),
        };
        builder.with_root_certificates(roots)
    };

    let mut cfg = match client_identity {
        Some((mat, true)) => {
            let chain = load_certs_pem(&mat.cert_chain_pem)?;
            let key = load_private_key_pem(&mat.private_key)?;
            wants_client
                .with_client_auth_cert(chain, key)
                .map_err(|err| NetworkError::TlsFailed {
                    operation: "client_auth_cert",
                    reason: Arc::from(err.to_string()),
                })?
        }
        _ => wants_client.with_no_client_auth(),
    };

    cfg.alpn_protocols = policy
        .alpn_protocols
        .iter()
        .map(|p| p.as_bytes().to_vec())
        .collect();
    Ok(cfg)
}

/// Explicit opt-in insecure verifier (NEVER enabled by default).
#[derive(Debug)]
struct NoVerifyServerCert;

impl ServerCertVerifier for NoVerifyServerCert {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        ring_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// Public engine-neutral handle encapsulating an active `tokio-rustls` acceptor with
/// zero-downtime certificate rotation.
#[derive(Clone)]
pub struct RustlsAcceptorHandle {
    acceptor: tokio_rustls::TlsAcceptor,
    resolver: Arc<RotatingCertResolver>,
}

impl std::fmt::Debug for RustlsAcceptorHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RustlsAcceptorHandle")
            .finish_non_exhaustive()
    }
}

impl RustlsAcceptorHandle {
    /// Builds a rotating TLS/mTLS server acceptor handle from `policy` and `material`.
    pub fn try_new(policy: &TlsPolicy, material: &TlsMaterial) -> Result<Self, NetworkError> {
        let resolver = Arc::new(RotatingCertResolver::from_material(material)?);
        let cfg = build_server_config(policy, material, Arc::clone(&resolver))?;
        Ok(Self {
            acceptor: tokio_rustls::TlsAcceptor::from(Arc::new(cfg)),
            resolver,
        })
    }

    /// Atomically rotates the server certificate used for subsequent TLS handshakes.
    pub fn rotate(&self, next: &TlsMaterial) -> Result<(), NetworkError> {
        self.resolver.rotate(next)
    }

    /// Exposes the underlying `tokio_rustls::TlsAcceptor` for adapter I/O.
    #[must_use]
    pub fn inner(&self) -> &tokio_rustls::TlsAcceptor {
        &self.acceptor
    }
}

/// Public engine-neutral helper performing a real TLS/mTLS HTTP/1.1 client exchange.
pub fn https_get_once(
    addr: std::net::SocketAddr,
    server_name: &str,
    path: &str,
    policy: &TlsPolicy,
    ca_pem: Option<&[u8]>,
    client_identity: Option<&TlsMaterial>,
) -> Result<String, NetworkError> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let client_cfg = build_client_config(policy, ca_pem, client_identity.map(|m| (m, true)))?;
    let sni =
        ServerName::try_from(server_name.to_owned()).map_err(|err| NetworkError::TlsFailed {
            operation: "parse_sni",
            reason: Arc::from(err.to_string()),
        })?;
    let connector = tokio_rustls::TlsConnector::from(Arc::new(client_cfg));

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|err| NetworkError::InternalFailure {
            reason: Arc::from(err.to_string()),
        })?;

    rt.block_on(async move {
        let tcp = tokio::net::TcpStream::connect(addr).await.map_err(|err| {
            NetworkError::SocketFailed {
                operation: "connect",
                reason: Arc::from(err.to_string()),
                source: None,
            }
        })?;
        let mut tls = connector
            .connect(sni, tcp)
            .await
            .map_err(|err| NetworkError::TlsFailed {
                operation: "handshake",
                reason: Arc::from(err.to_string()),
            })?;
        let req =
            format!("GET {path} HTTP/1.1\r\nHost: {server_name}\r\nConnection: close\r\n\r\n");
        tls.write_all(req.as_bytes())
            .await
            .map_err(|err| NetworkError::SocketFailed {
                operation: "write",
                reason: Arc::from(err.to_string()),
                source: None,
            })?;
        let mut out = String::new();
        tls.read_to_string(&mut out)
            .await
            .map_err(|err| NetworkError::SocketFailed {
                operation: "read",
                reason: Arc::from(err.to_string()),
                source: None,
            })?;
        Ok(out)
    })
}

/// Spawns a real loopback HTTPS / mTLS server thread for integration tests or local listeners.
pub fn spawn_https_server(
    bind_addr: std::net::SocketAddr,
    handle: RustlsAcceptorHandle,
    body: &'static str,
) -> Result<
    (
        std::net::SocketAddr,
        Arc<std::sync::atomic::AtomicBool>,
        std::thread::JoinHandle<()>,
    ),
    NetworkError,
> {
    use std::sync::atomic::{AtomicBool, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .map_err(|err| NetworkError::InternalFailure {
            reason: Arc::from(err.to_string()),
        })?;
    let std_listener =
        std::net::TcpListener::bind(bind_addr).map_err(|err| NetworkError::SocketFailed {
            operation: "bind",
            reason: Arc::from(err.to_string()),
            source: None,
        })?;
    std_listener
        .set_nonblocking(true)
        .map_err(|err| NetworkError::SocketFailed {
            operation: "configure",
            reason: Arc::from(err.to_string()),
            source: None,
        })?;
    let local_addr = std_listener
        .local_addr()
        .map_err(|err| NetworkError::SocketFailed {
            operation: "local_addr",
            reason: Arc::from(err.to_string()),
            source: None,
        })?;
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);

    let join = std::thread::Builder::new()
        .name("taiz-https-server".into())
        .spawn(move || {
            rt.block_on(async move {
                let Ok(listener) = tokio::net::TcpListener::from_std(std_listener) else {
                    return;
                };
                while !stop_bg.load(Ordering::Acquire) {
                    let accept = tokio::time::timeout(
                        std::time::Duration::from_millis(50),
                        listener.accept(),
                    )
                    .await;
                    let Ok(Ok((stream, _))) = accept else {
                        continue;
                    };
                    let acceptor = handle.inner().clone();
                    tokio::spawn(async move {
                        let Ok(mut tls) = acceptor.accept(stream).await else {
                            return;
                        };
                        let mut buf = [0_u8; 1024];
                        let _ = tls.read(&mut buf).await;
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = tls.write_all(resp.as_bytes()).await;
                        let _ = tls.shutdown().await;
                    });
                }
            });
        })
        .map_err(|err| NetworkError::InternalFailure {
            reason: Arc::from(err.to_string()),
        })?;

    Ok((local_addr, stop, join))
}

#[allow(dead_code)]
fn _unused_client_cert_verified_guard(_: ClientCertVerified) {}
