fn main() {
    use unifychat_core::sqlcipher;
    let key = "3605f6691095a993f03d5009c918352ef5be31ae31e8f000212b81ff058da773";
    let db = std::path::Path::new("/tmp/trae-udata/ModularData/ai-agent/database.db");
    let out = std::path::Path::new("/tmp/trae-full.db");
    sqlcipher::decrypt_to(db, key, out).expect("decrypt");
    match sqlcipher::merge_wal(std::path::Path::new("/tmp/trae-udata/ModularData/ai-agent/database.db-wal"), key, out) {
        Ok(n) => println!("WAL frames merged: {}", n),
        Err(e) => println!("WAL merge: {}", e),
    }
}
