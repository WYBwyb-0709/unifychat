fn main() {
    use unifychat_core::sqlcipher;
    let key = "32075e7ab27b8f18247e9bde136f81006939a1ade5628e7b65b80c9ef9e8a579";
    let r = sqlcipher::decrypt_to(std::path::Path::new("/tmp/probe.db"), key, std::path::Path::new("/tmp/rust-dec.db"));
    println!("decrypt: {:?}", r);
    let conn = rusqlite::Connection::open_with_flags("/tmp/rust-dec.db", rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let rows: Vec<String> = conn.prepare("SELECT a FROM t").unwrap().query_map([], |row| row.get(0)).unwrap().filter_map(Result::ok).collect();
    println!("rows: {:?}", rows);
    let ok: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    println!("integrity: {}", ok);
}
