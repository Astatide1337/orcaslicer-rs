use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    thread,
    time::Duration,
};

use orca_hosts::{ConsoleMessage, TcpConsole};

#[test]
fn console_sends_raw_data_and_waits_for_one_complete_ack_per_command() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut reader = BufReader::new(socket);
        let mut raw = [0; 4];
        reader.read_exact(&mut raw).unwrap();
        assert_eq!(&raw, b"data");

        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert_eq!(line, "M23 test part.gcode\n");
        reader.get_mut().write_all(b"busy\n OK \r\n").unwrap();

        line.clear();
        reader.read_line(&mut line).unwrap();
        assert_eq!(line, "M24\n");
        reader.get_mut().write_all(b"ok\n").unwrap();
    });
    TcpConsole { host: "127.0.0.1", port }
        .run(&[
            ConsoleMessage::Data(b"data"),
            ConsoleMessage::Command("M23 test part.gcode"),
            ConsoleMessage::Command("M24"),
        ])
        .unwrap();
    server.join().unwrap();
}
