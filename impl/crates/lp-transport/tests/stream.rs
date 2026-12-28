//! What the other device sees of a stream that is let go of: a clean end
//! after whole messages, a reset after one that was cut short.

use std::time::Duration;

use lp_core::Error;
use lp_crypto::signing::SigningKey;
use lp_transport::quic::Endpoint;
use lp_transport::stream::FramedStream;

#[tokio::test]
async fn a_message_cut_short_resets_its_stream_and_a_whole_one_ends_it() {
    let endpoint = || {
        let key = SigningKey::generate().unwrap();
        Endpoint::bind("127.0.0.1:0".parse().unwrap(), &key).unwrap()
    };
    let (a, b) = (endpoint(), endpoint());
    let to = b.local_addr().unwrap();
    let accepting = b.clone();
    let accept = tokio::spawn(async move { accepting.accept().await.unwrap().unwrap() });
    let ab = a.connect(to).await.unwrap();
    let ba = accept.await.unwrap();

    // Two of these are more than a stream takes unread.
    let large = "x".repeat(1_000_000);
    for (cut_short, finished) in [(false, false), (true, false), (true, true)] {
        let (send, recv) = ab.open_bi().await.unwrap();
        let mut sender = FramedStream::new(send, recv);
        sender.send(&large).await.unwrap();
        if cut_short {
            let sent = tokio::time::timeout(Duration::from_millis(200), sender.send(&large)).await;
            assert!(sent.is_err(), "the second is held back");
        }
        let (send, recv) = ba.accept_bi().await.unwrap();
        let mut receiver = FramedStream::new(send, recv);
        if finished {
            sender.finish();
        }
        drop(sender);
        let end = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match receiver.recv::<String>().await {
                    Ok(Some(_)) => {}
                    end => break end,
                }
            }
        })
        .await
        .expect("an end in time");
        match (cut_short, end) {
            (false, Ok(None)) => {}
            (true, Err(Error::Transport(e))) if e.contains("reset") => {}
            (_, end) => panic!("cut short: {cut_short}, ended with {end:?}"),
        }
    }
}
