fn main() {
    use unifychat_core::sqlcipher;
    let keys = [
        "59af316b8a19467eb2f0e4ccbcdf1418",
        "7dd5763c7edb9f01b2bfa37b2f7c45a521bd316ffd58087adaaef8f9f967d010",
    ];
    for k in keys {
        let out = format!("/tmp/trae-dec-{}.db", &k[..8]);
        let r = sqlcipher::decrypt_to(
            std::path::Path::new("/tmp/trae-udata/ModularData/ai-agent/database.db"),
            k,
            std::path::Path::new(&out),
        );
        println!("key={} -> {:?}", &k[..12], r);
        if r.is_ok() {
            let conn = rusqlite::Connection::open_with_flags(&out, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
            let ok: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
            println!("  integrity: {}", ok);
            let tables: Vec<String> = conn.prepare("SELECT name FROM sqlite_master WHERE type='table'").unwrap().query_map([], |r| r.get(0)).unwrap().filter_map(Result::ok).collect();
            println!("  tables: {:?}", tables);
        }
    }
}
