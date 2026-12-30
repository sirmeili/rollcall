//! `rollcall::printer`, which the command-line tools use: the certificate is checked before
//! anything secret is sent (ADR-0012).

mod support;

use rollcall::printer::connection::{Connection, Printer, PrinterError};
use support::fake_broker::{ACCESS_CODE, FakeBroker};

fn printer(broker: &FakeBroker) -> Printer {
    let mut printers: Vec<Printer> = serde_json::from_str(&broker.printers("P", "S1")).unwrap();
    printers.remove(0)
}

/// `Connection` has no `Debug`, which `unwrap_err` needs.
fn error(result: Result<Connection, PrinterError>) -> PrinterError {
    result.err().expect("it connected")
}

#[tokio::test]
async fn the_pinned_certificate_is_accepted_in_any_case() {
    let broker = FakeBroker::start();
    let printer = printer(&broker);

    let pin = printer.fingerprint().await.unwrap();
    assert_eq!(pin, broker.sha256);
    assert!(broker.clients().is_empty());

    let connection = printer.connect("test", &pin.to_uppercase()).await;
    assert!(connection.is_ok());
    assert_eq!(broker.clients()[0].access_code, ACCESS_CODE);
}

#[tokio::test]
async fn another_certificate_is_refused_before_the_login() {
    let broker = FakeBroker::start();

    let refused = error(printer(&broker).connect("test", &"0".repeat(64)).await);

    assert_eq!(
        refused.to_string(),
        "the printer's certificate does not match the pinned one"
    );
    let PrinterError::OtherCertificate(presented) = refused else {
        panic!("{refused}")
    };
    assert_eq!(presented, broker.sha256);
    assert!(broker.clients().is_empty());
}

#[tokio::test]
async fn what_is_not_a_printer_is_unreachable() {
    let broker = FakeBroker::start();
    let mut printer = printer(&broker);
    // It accepts connections, and closes each one without a word.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    printer.port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            drop(listener.accept().await);
        }
    });

    let refused = error(printer.connect("test", &broker.sha256).await);

    assert!(matches!(refused, PrinterError::Unreachable(_)));
    assert!(!refused.to_string().contains(ACCESS_CODE));
}
