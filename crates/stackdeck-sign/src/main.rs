//! 发布签名工具：读取 minisign 私钥（base64 文本或文件路径），对安装包签名并写出 Tauri 兼容的 .sig 文件。
use base64::{engine::general_purpose::STANDARD, Engine as _};
use minisign::{sign, KeyAlgorithm, KeyPair, SecretKeyBox};
use std::error::Error;
use std::fs;
use std::path::Path;

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 3 && args[1] == "--generate-key" {
        let dir = Path::new(&args[2]);
        fs::create_dir_all(dir)?;
        let kp = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519)?;
        let sk_text = kp.sk.to_box(None)?.into_string();
        let pk_text = kp.pk.to_box()?.into_string();
        let key_path = dir.join("stackdeck.key");
        fs::write(&key_path, &sk_text)?;
        fs::write(dir.join("stackdeck.key.pub"), &pk_text)?;
        println!("private_key={}", key_path.display());
        println!("public_key_base64={}", STANDARD.encode(&pk_text));
        return Ok(());
    }
    if args.len() < 2 {
        return Err("用法：stackdeck-sign <安装包路径> [版本号] | --generate-key <目录>".into());
    }
    let file = &args[1];
    let version = args.get(2).cloned().unwrap_or_default();
    let raw_key = std::env::var("STACKDECK_SIGNING_PRIVATE_KEY")
        .or_else(|_| std::env::var("TAURI_SIGNING_PRIVATE_KEY"))
        .map_err(|_| "缺少 STACKDECK_SIGNING_PRIVATE_KEY（或兼容的 TAURI_SIGNING_PRIVATE_KEY）环境变量")?;
    let key_text = if Path::new(raw_key.trim()).is_file() {
        fs::read_to_string(raw_key.trim())?
    } else {
        let decoded = STANDARD.decode(raw_key.trim())
            .map_err(|e| format!("私钥既不是文件路径，也不是有效的 base64：{e}"))?;
        String::from_utf8(decoded).map_err(|_| "私钥 base64 解码后不是 UTF-8 文本")?
    };
    let password = std::env::var("STACKDECK_SIGNING_KEY_PASSWORD").ok().filter(|s| !s.is_empty())
        .or_else(|| std::env::var("TAURI_SIGNING_PRIVATE_KEY_PASSWORD").ok().filter(|s| !s.is_empty()));
    let key_box = SecretKeyBox::from_string(&key_text)?;
    let secret_key = match password {
        Some(p) => key_box.into_secret_key(Some(p))?,
        None => key_box.into_unencrypted_secret_key()?,
    };
    let file_name = Path::new(file).file_name().and_then(|s| s.to_str()).unwrap_or("setup.exe");
    let trusted_comment = format!("timestamp:{}\tfile:{}\tversion:{}", stackcore::util::now_unix(), file_name, version);
    let data = fs::read(file)?;
    let sig = sign(None, &secret_key, &data[..], Some(&trusted_comment), None)?;
    let encoded = STANDARD.encode(sig.to_string());
    let sig_path = format!("{file}.sig");
    fs::write(&sig_path, encoded)?;
    println!("{sig_path}");
    Ok(())
}