use rustls::{
    ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme, StreamOwned,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{WebPkiSupportedAlgorithms, ring, verify_tls12_signature, verify_tls13_signature},
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use std::{
    fs, io,
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

pub(super) type Stream = StreamOwned<ClientConnection, TcpStream>;
const TIMEOUT: Duration = Duration::from_secs(4);
pub(super) const CHANGED: &str =
    "Printer certificate changed. Check the printer's identity before resetting its saved certificate.";

#[derive(Debug)]
struct Pin {
    path: PathBuf,
    algorithms: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for Pin {
    fn verify_server_cert(
        &self,
        leaf: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        match fs::read(&self.path) {
            Ok(pinned) if pinned != leaf.as_ref() => Err(rustls::Error::General(CHANGED.into())),
            Ok(_) => Ok(ServerCertVerified::assertion()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(ServerCertVerified::assertion()),
            Err(_) => Err(rustls::Error::General("Could not read the saved printer certificate.".into())),
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, signature, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, signature, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

pub(super) fn config(pin: PathBuf) -> Arc<ClientConfig> {
    let provider = Arc::new(ring::default_provider());
    let verifier = Pin { path: pin, algorithms: provider.signature_verification_algorithms };
    Arc::new(
        ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("ring supports the default TLS versions")
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(verifier))
            .with_no_client_auth(),
    )
}

pub(super) fn open(addr: SocketAddr, serial: &str, config: Arc<ClientConfig>) -> Result<Stream, String> {
    handshake(connect(addr)?, serial, config)
}

pub(super) fn connect(addr: SocketAddr) -> Result<TcpStream, String> {
    let socket = TcpStream::connect_timeout(&addr, TIMEOUT).map_err(|_| offline(addr))?;
    socket.set_read_timeout(Some(TIMEOUT)).map_err(|_| offline(addr))?;
    socket.set_write_timeout(Some(TIMEOUT)).map_err(|_| offline(addr))?;
    Ok(socket)
}

pub(super) fn handshake(mut socket: TcpStream, serial: &str, config: Arc<ClientConfig>) -> Result<Stream, String> {
    let name = ServerName::try_from(serial.to_owned()).map_err(|_| "Invalid printer serial number.")?;
    let mut session = ClientConnection::new(config, name).map_err(|_| "Could not initialize printer TLS.")?;
    while session.is_handshaking() {
        session.complete_io(&mut socket).map_err(|error| -> String {
            if error
                .get_ref()
                .and_then(|cause| cause.downcast_ref::<rustls::Error>())
                .is_some_and(|cause| matches!(cause, rustls::Error::General(text) if text == CHANGED))
            {
                CHANGED.into()
            } else {
                "Secure connection to the printer failed.".into()
            }
        })?;
    }
    Ok(StreamOwned::new(session, socket))
}

/// Remembers the certificate of a printer that accepted the access code. Before that it may be another device at a
/// mistyped address, and its certificate would lock out the real printer. A concurrent first connection must agree
/// with the winner. Every later connection has to show the same one.
pub(super) fn keep(stream: &Stream, pin: &Path) -> Result<(), String> {
    let chain = stream.conn.peer_certificates();
    let leaf = chain.and_then(|chain| chain.first()).ok_or("Printer did not present a certificate.")?;
    match fs::read(pin) {
        Ok(saved) if saved == leaf.as_ref() => {}
        Ok(_) => return Err(CHANGED.into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            super::save(pin, leaf.as_ref(), false).map_err(|_| "Could not save the printer certificate.")?;
            if fs::read(pin).map_err(|_| "Could not read the saved printer certificate.")? != leaf.as_ref() {
                return Err(CHANGED.into());
            }
        }
        Err(_) => return Err("Could not read the saved printer certificate.".into()),
    }
    Ok(())
}

pub(super) fn offline(addr: SocketAddr) -> String {
    format!("Printer offline. Could not reach {addr}.")
}
