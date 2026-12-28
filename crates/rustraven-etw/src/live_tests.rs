use super::*;
use rustraven_telemetry::collect_for_test;

#[test]
fn explore() {
    {
        let s = Session::start(&format!("RustRavenTestP{}", std::process::id())).unwrap();
        for p in Provider::ALL {
            println!("ENABLE {} {:?}", p.name(), s.enable(p));
        }
        println!("{:?}", s.losses());
    }
    let etw = Etw::new(format!("RustRavenTest{}", std::process::id()));
    let act = std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(2));
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let _c = std::net::TcpStream::connect(l.local_addr().unwrap());
        let _ = std::net::ToSocketAddrs::to_socket_addrs("rustraven-test.invalid:80");
        let _ = std::net::ToSocketAddrs::to_socket_addrs("localhost:80");
        let _ = std::process::Command::new("cmd.exe")
            .args(["/c", "exit 7"])
            .status();
    });
    let (result, events) = collect_for_test(&etw, Duration::from_secs(8), |_| false);
    act.join().unwrap();
    println!("RESULT {result:?} {}", events.len());
    let mut counts = std::collections::BTreeMap::new();
    for e in &events {
        *counts
            .entry((e.source.provider.clone(), e.source.event_id))
            .or_insert(0) += 1;
    }
    println!("COUNTS {counts:?}");
}
