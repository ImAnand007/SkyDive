use skydive_core::ports::*;
use skydive_local::Local;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

async fn answer(status: &'static str) -> String {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move {
        let (mut s, _) = l.accept().await.unwrap();
        // Read the whole request first: closing with some of it unread resets the connection.
        let mut buf = [0; 4096];
        while let Ok(Ok(1..)) = tokio::time::timeout(std::time::Duration::from_millis(200), s.read(&mut buf)).await {}
        let _ = s.write_all(format!("HTTP/1.1 {status}\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{{}}").as_bytes()).await;
    });
    at
}

#[tokio::test]
async fn says_how_to_fix_a_missing_model_or_server() {
    let missing = Local::at(&answer("404 Not Found").await).unwrap().prepare().await.unwrap_err();
    assert!(matches!(&missing, ModelError::Fatal(m) if m.contains("ollama pull")), "{missing}");
    // Port 9 is not listening.
    let down = Local::at("http://127.0.0.1:9").unwrap().prepare().await.unwrap_err();
    assert!(matches!(&down, ModelError::Fatal(m) if m.contains("Open Ollama")), "{down}");
    Local::at(&answer("200 OK").await).unwrap().prepare().await.unwrap();
}
