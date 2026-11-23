// Windows 下验证 keyfind：用法 keyfind_arg.exe <db路径> <缓存目录>
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let db = std::path::PathBuf::from(&args[1]);
    let cache = std::path::PathBuf::from(args.get(2).map(|s| s.as_str()).unwrap_or("."));
    let pids = unifychat_core::keyfind::trae_processes();
    println!("Trae processes found: {} {:?}", pids.len(), pids.iter().map(|(p, n)| format!("{}:{}", p, n)).collect::<Vec<_>>());
    let t0 = std::time::Instant::now();
    match unifychat_core::keyfind::resolve(&db, &cache) {
        Ok(k) => println!("FOUND in {:?}: {}...", t0.elapsed(), &k[..16]),
        Err(e) => println!("FAILED after {:?}: {}", t0.elapsed(), e),
    }
}
