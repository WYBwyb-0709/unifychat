// Windows 内存扫描验证用的假 Trae 进程：
// 分配一块内存，写入 fixture 密钥 + 几个干扰候选，然后常驻。
// 用法: fake_trae.exe <64hex密钥>
fn main() {
    let key = std::env::args().nth(1).unwrap_or_else(|| {
        "32075e7ab27b8f18247e9bde136f81006939a1ade5628e7b65b80c9ef9e8a579".into()
    });
    let mut buf = vec![0u8; 4 * 1024 * 1024];
    let mut put = |off: usize, s: &str, b: &mut [u8]| {
        b[off..off + s.len()].copy_from_slice(s.as_bytes());
    };
    // 真实密钥（放在随机偏移，模拟进程堆布局）
    let koff = 1_317_311;
    put(koff, &key, &mut buf);
    // 干扰候选：63 位（不合法）、65 位（应截取前 64）、分段被非 hex 打断
    put(2_000_001, &"a".repeat(63), &mut buf);
    put(2_200_001, &"b".repeat(65), &mut buf);
    put(2_400_001, &(format!("{}z{}", "c".repeat(60), "d".repeat(60))), &mut buf);
    println!("fake-trae ready, key at offset {}", koff);
    // 防止 buf 被优化掉：读一次首字节打印
    println!("buf[{}]=0x{:02x} buf len={}", koff, buf[koff], buf.len());
    loop {
        std::thread::sleep(std::time::Duration::from_secs(3600));
    }
}
