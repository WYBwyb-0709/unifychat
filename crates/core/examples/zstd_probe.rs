fn main() {
    let p = std::env::args().nth(1).unwrap();
    let f = std::fs::File::open(&p).unwrap();
    let dec = zstd::stream::Decoder::new(f).unwrap();
    use std::io::BufRead;
    let mut n = 0;
    let mut last_err = String::new();
    for line in std::io::BufReader::new(dec).lines() {
        match line {
            Ok(l) => { n += 1; if l.contains("user/message") { println!("has user/message"); } }
            Err(e) => { last_err = e.to_string(); break; }
        }
    }
    println!("lines={} last_err={}", n, last_err);
}
