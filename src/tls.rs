use std::net::TcpStream;
use std::sync::Arc;
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{
    CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct, Error,
    ProtocolVersion, RootCertStore, SignatureScheme,
};

use crate::request::Prepared;

pub fn connect(
    request: &Prepared,
    socket: &mut TcpStream,
    limit: Duration,
) -> Result<ClientConnection, String> {
    let name = ServerName::try_from(request.host.clone())
        .map_err(|_| format!("{} is not a valid TLS server name", request.host))?;
    let config = config(request.verify_certificate)?;
    let mut session = ClientConnection::new(config, name).map_err(|e| explain(&e))?;

    socket
        .set_read_timeout(Some(limit))
        .map_err(|e| e.to_string())?;
    while session.is_handshaking() {
        session.complete_io(socket).map_err(|e| {
            let cause = e.get_ref().and_then(|inner| inner.downcast_ref::<Error>());
            match cause {
                Some(error) => explain(error),
                None => format!("The TLS handshake failed: {e}"),
            }
        })?;
    }
    Ok(session)
}

pub fn describe(session: &ClientConnection) -> String {
    let version = match session.protocol_version() {
        Some(ProtocolVersion::TLSv1_3) => "TLS 1.3",
        Some(ProtocolVersion::TLSv1_2) => "TLS 1.2",
        _ => "TLS",
    };
    match session.negotiated_cipher_suite() {
        Some(suite) => format!("{version} with {:?}", suite.suite()),
        None => version.into(),
    }
}

fn config(verify_certificate: bool) -> Result<Arc<ClientConfig>, String> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let builder = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?;

    let builder = if verify_certificate {
        let mut trusted = RootCertStore::empty();
        trusted.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
        if trusted.is_empty() {
            return Err("This computer has no trusted certificates installed".into());
        }
        builder.with_root_certificates(trusted)
    } else {
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AnyCertificate(provider)))
    };
    Ok(Arc::new(builder.with_no_client_auth()))
}

fn explain(error: &Error) -> String {
    match error {
        Error::InvalidCertificate(reason) => {
            let reason = match reason {
                CertificateError::UnknownIssuer => "this computer does not know who issued it",
                CertificateError::Expired | CertificateError::ExpiredContext { .. } => {
                    "it has expired"
                }
                CertificateError::NotValidForName
                | CertificateError::NotValidForNameContext { .. } => "it belongs to another host",
                CertificateError::Other(_) => "it is not a server certificate, or is self-signed",
                other => &other.to_string(),
            };
            format!(
                "The certificate is not trusted: {reason}. \
                 To send anyway, turn off Check certificate."
            )
        }
        other => format!("The TLS handshake failed: {other}"),
    }
}

/// Used only when the user turns off the certificate check for a request.
#[derive(Debug)]
struct AnyCertificate(Arc<CryptoProvider>);

impl ServerCertVerifier for AnyCertificate {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let algorithms = &self.0.signature_verification_algorithms;
        verify_tls12_signature(message, certificate, signature, algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let algorithms = &self.0.signature_verification_algorithms;
        verify_tls13_signature(message, certificate, signature, algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}
