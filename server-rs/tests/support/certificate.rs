//! A certificate that a fake makes for itself, as a printer does. It is for this machine, and is
//! made when a test runs, never stored.

use std::net::Ipv4Addr;

use openssl::asn1::Asn1Time;
use openssl::hash::MessageDigest;
use openssl::pkey::PKey;
use openssl::rsa::Rsa;
use openssl::ssl::{SslAcceptor, SslMethod};
use openssl::x509::extension::SubjectAlternativeName;
use openssl::x509::{X509, X509NameBuilder};

/// The certificate, and what answers a client with it.
pub fn own_certificate() -> (X509, SslAcceptor) {
    let key = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
    let mut name = X509NameBuilder::new().unwrap();
    name.append_entry_by_text("CN", "a-fake").unwrap();
    let name = name.build();
    let mut certificate = X509::builder().unwrap();
    // The third version, which has extensions.
    certificate.set_version(2).unwrap();
    certificate.set_subject_name(&name).unwrap();
    certificate.set_issuer_name(&name).unwrap();
    certificate.set_pubkey(&key).unwrap();
    let (start, end) = (Asn1Time::days_from_now(0), Asn1Time::days_from_now(1));
    certificate.set_not_before(&start.unwrap()).unwrap();
    certificate.set_not_after(&end.unwrap()).unwrap();
    let here = SubjectAlternativeName::new()
        .ip(&Ipv4Addr::LOCALHOST.to_string())
        .build(&certificate.x509v3_context(None, None))
        .unwrap();
    certificate.append_extension(here).unwrap();
    certificate.sign(&key, MessageDigest::sha256()).unwrap();
    let certificate = certificate.build();

    let mut acceptor = SslAcceptor::mozilla_intermediate_v5(SslMethod::tls_server()).unwrap();
    acceptor.set_certificate(&certificate).unwrap();
    acceptor.set_private_key(&key).unwrap();
    (certificate, acceptor.build())
}
