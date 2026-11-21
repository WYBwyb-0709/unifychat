use sha2::{Digest, Sha256, Sha512};
use pbkdf2::pbkdf2_hmac;
use hmac::{Hmac, Mac};

fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{:02x}", x)).collect() }

fn try_key(k: &str, tag: &str) {
    let out = format!("/tmp/trae-dec-{}.db", tag);
    let r = unifychat_core::sqlcipher::decrypt_to(
        std::path::Path::new("/tmp/trae-udata/ModularData/ai-agent/database.db"),
        k, std::path::Path::new(&out));
    println!("{} -> {:?}", tag, r.as_ref().map(|_| "OK").map_err(|e| e.clone()));
}

fn main() {
    let pass = "59af316b8a19467eb2f0e4ccbcdf1418";
    let buf = std::fs::read("/tmp/trae-udata/ModularData/ai-agent/database.db").unwrap();
    let salt = &buf[0..16];

    // 1. SQLCipher4 默认：PBKDF2-SHA512(pass, salt, 256000) dkLen=64
    let mut k1 = vec![0u8; 64];
    pbkdf2_hmac::<Sha512>(pass.as_bytes(), salt, 256000, &mut k1);
    try_key(&hex(&k1), "pbkdf2_512_256k_64");
    // 2. dkLen=32
    let mut k2 = vec![0u8; 32];
    pbkdf2_hmac::<Sha512>(pass.as_bytes(), salt, 256000, &mut k2);
    try_key(&hex(&k2), "pbkdf2_512_256k_32");
    // 3. PBKDF2-SHA256
    let mut k3 = vec![0u8; 32];
    pbkdf2_hmac::<Sha256>(pass.as_bytes(), salt, 256000, &mut k3);
    try_key(&hex(&k3), "pbkdf2_256_256k_32");
    // 4. sha512(pass) 直接
    try_key(&hex(Sha512::digest(pass.as_bytes()).as_slice()), "sha512_pass");
    // 5. sha256(pass)
    try_key(&hex(Sha256::digest(pass.as_bytes()).as_slice()), "sha256_pass");
    // 6. hmac-sha512(pass, salt)
    type H = Hmac<Sha512>;
    let mut m = H::new_from_slice(pass.as_bytes()).unwrap();
    m.update(salt);
    try_key(&hex(m.finalize().into_bytes().as_slice()), "hmac512_pass_salt");
    // 7. pbkdf2 2 轮（与本项目 hmac_key 派生一致的参数风格）
    let mut k7 = vec![0u8; 64];
    pbkdf2_hmac::<Sha512>(pass.as_bytes(), salt, 2, &mut k7);
    try_key(&hex(&k7), "pbkdf2_512_2iter_64");
    // 8. 不带 salt 的 pbkdf2 256k
    let mut k8 = vec![0u8; 64];
    pbkdf2_hmac::<Sha512>(pass.as_bytes(), b"", 256000, &mut k8);
    try_key(&hex(&k8), "pbkdf2_nosalt_64");
}
