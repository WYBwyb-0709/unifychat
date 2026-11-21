use std::io::BufRead;
fn main() {
    let file = std::fs::File::open("/tmp/key-cands.txt").unwrap();
    let mut n = 0;
    for line in std::io::BufReader::new(file).lines() {
        let k = line.unwrap();
        if k.len() != 64 { continue; }
        let out = "/tmp/trae-dec-cand.db";
        if unifychat_core::sqlcipher::decrypt_to(
            std::path::Path::new("/tmp/trae-udata/ModularData/ai-agent/database.db"),
            &k, std::path::Path::new(out)).is_ok()
        {
            println!("FOUND KEY: {}", k);
            n += 1;
        }
    }
    println!("done, matched {}", n);
}
