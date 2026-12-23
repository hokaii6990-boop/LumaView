use anyhow::{Context, Result, bail};
use ed25519_dalek::{Signer, SigningKey};
use flate2::Compression;
use flate2::write::GzEncoder;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Serialize)]
struct Manifest {
    version: String,
    notes: String,
    exe_sha256: String,
    exe_ed25519_sig: String,
    exe_gz_size: u64,
    published_at: String,
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn hex_decode(s: &str) -> Result<Vec<u8>> {
    let s = s.trim();
    if !s.len().is_multiple_of(2) {
        bail!("invalid hex length");
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    for chunk in s.as_bytes().as_chunks::<2>().0 {
        let pair = std::str::from_utf8(chunk)?;
        out.push(u8::from_str_radix(pair, 16)?);
    }
    Ok(out)
}

fn random_hex(n_bytes: usize) -> Result<String> {
    let mut buf = vec![0u8; n_bytes];
    getrandom::fill(&mut buf).map_err(|e| anyhow::anyhow!("getrandom failed: {e}"))?;
    Ok(hex_encode(&buf))
}

fn default_secrets_dir() -> Result<PathBuf> {
    let home = std::env::var("USERPROFILE").context("USERPROFILE not set")?;
    Ok(PathBuf::from(home).join(".lumaview-release"))
}

fn cmd_keygen(base_origin: &str, broker_script: Option<&str>) -> Result<()> {
    let dir = default_secrets_dir()?;
    fs::create_dir_all(&dir)?;
    let env_path = dir.join("release.env");
    if env_path.exists() {
        println!("EXISTING_CONFIG={}", env_path.display());
        return Ok(());
    }

    let mut sk_bytes = [0u8; 32];
    getrandom::fill(&mut sk_bytes).map_err(|e| anyhow::anyhow!("getrandom failed: {e}"))?;
    let sk = SigningKey::from_bytes(&sk_bytes);
    let vk = sk.verifying_key();

    let priv_hex = hex_encode(&sk.to_bytes());
    let pub_hex = hex_encode(vk.as_bytes());
    let app_key = random_hex(32)?;
    let route_prefix = format!("lv-{}", random_hex(8)?);
    let base_url = format!("{}/{}", base_origin.trim_end_matches('/'), route_prefix);

    let mut content = format!(
        "LUMAVIEW_UPDATE_BASE_URL={base_url}\n\
         LUMAVIEW_UPDATE_ROUTE_PREFIX=/{route_prefix}\n\
         LUMAVIEW_UPDATE_APP_KEY={app_key}\n\
         LUMAVIEW_UPDATE_PUBKEY_HEX={pub_hex}\n\
         LUMAVIEW_UPDATE_PRIVKEY_HEX={priv_hex}\n"
    );
    if let Some(broker) = broker_script {
        content.push_str(&format!("LUMAVIEW_BROKER_SCRIPT={broker}\n"));
    }
    fs::write(&env_path, content)?;
    println!("GENERATED_CONFIG={}", env_path.display());
    println!("PUBLIC_KEY={pub_hex}");
    Ok(())
}

fn cmd_pack(exe_path: PathBuf, version: String, notes: String, out_dir: PathBuf) -> Result<()> {
    let priv_hex = std::env::var("LUMAVIEW_UPDATE_PRIVKEY_HEX")
        .context("LUMAVIEW_UPDATE_PRIVKEY_HEX env var required")?;
    let priv_bytes: [u8; 32] = hex_decode(&priv_hex)?
        .try_into()
        .map_err(|_| anyhow::anyhow!("private key must be 32 bytes"))?;
    let sk = SigningKey::from_bytes(&priv_bytes);

    fs::create_dir_all(&out_dir)?;
    let gz_name = format!("LumaView-{version}.exe.gz");
    let gz_path = out_dir.join(&gz_name);

    let mut in_file = File::open(&exe_path).context("open LumaView.exe")?;
    let out_file = File::create(&gz_path).context("create .exe.gz")?;
    let mut encoder = GzEncoder::new(out_file, Compression::best());
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];

    loop {
        let n = in_file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        encoder.write_all(&buf[..n])?;
    }
    encoder.finish()?;

    let sha256_hex = hex_encode(&hasher.finalize());
    let message = format!("lumaview:{version}:{sha256_hex}");
    let sig = sk.sign(message.as_bytes());
    let sig_hex = hex_encode(&sig.to_bytes());
    let gz_size = fs::metadata(&gz_path)?.len();
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    let manifest = Manifest {
        version: version.clone(),
        notes,
        exe_sha256: sha256_hex,
        exe_ed25519_sig: sig_hex,
        exe_gz_size: gz_size,
        published_at: format!("{now_secs}"),
    };

    let manifest_path = out_dir.join("manifest.json");
    fs::write(&manifest_path, serde_json::to_string_pretty(&manifest)?)?;
    println!("PACKED_GZ={}", gz_path.display());
    println!("PACKED_MANIFEST={}", manifest_path.display());
    println!("GZ_BYTES={gz_size}");
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("keygen") => {
            let origin = args.get(2).map(String::as_str).context(
                "usage: lumaview-sign keygen <https://your-update-host:port> [broker_script]",
            )?;
            let broker = args.get(3).map(String::as_str);
            cmd_keygen(origin, broker)
        }
        Some("pack") => {
            if args.len() < 6 {
                bail!("usage: lumaview-sign pack <exe_path> <version> <notes> <out_dir>");
            }
            cmd_pack(
                PathBuf::from(&args[2]),
                args[3].clone(),
                args[4].clone(),
                PathBuf::from(&args[5]),
            )
        }
        _ => bail!(
            "usage: lumaview-sign [keygen <origin> [broker] | pack <exe> <version> <notes> <out_dir>]"
        ),
    }
}

#[test]
fn manifest_encoding_roundtrip() {
    let bytes: Vec<_> = (0u8..=255).collect();
    assert_eq!(hex_decode(&hex_encode(&bytes)).unwrap(), bytes);
    assert!(hex_decode("bad").is_err());
    assert!(hex_decode("zz").is_err());
}
