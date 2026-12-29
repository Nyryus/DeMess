//! Cerca una versione più recente tra le release pubbliche su GitHub e ne scarica l'installatore.

use crate::Task;
use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

const LATEST: &str = "https://api.github.com/repos/Nyryus/DeMess/releases/latest";

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    /// Impronta calcolata da GitHub al caricamento, come `sha256:…`.
    digest: Option<String>,
    browser_download_url: String,
}

/// Una versione da installare.
#[derive(Debug)]
pub struct Update {
    pub version: String,
    size: u64,
    sha256: String,
    url: String,
}

fn agent() -> ureq::Agent {
    // I certificati sono quelli di Windows, così funziona anche dietro antivirus e reti aziendali che controllano il traffico.
    let tls = TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .https_only(true)
        .user_agent("DeMess")
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(20)))
        .timeout_recv_body(Some(Duration::from_secs(15 * 60)))
        .build()
        .into()
}

fn numbers(version: &str) -> Option<[u64; 3]> {
    let parts: Vec<u64> = version.split('.').map(|n| n.parse().ok()).collect::<Option<_>>()?;
    parts.try_into().ok()
}

fn newer(release: Release, current: &str) -> Result<Option<Update>> {
    let version = release.tag_name.trim_start_matches('v');
    let latest = numbers(version).with_context(|| format!("versione non riconosciuta: {version}"))?;
    if numbers(current).is_some_and(|c| c >= latest) {
        return Ok(None);
    }
    let asset = release
        .assets
        .into_iter()
        .find(|a| a.name.ends_with("_x64-setup.exe"))
        .with_context(|| format!("alla versione {version} manca l'installatore"))?;
    let sha256 = asset.digest.as_deref().and_then(|d| d.strip_prefix("sha256:"));
    let sha256 = sha256.context("manca l'impronta per controllare l'installatore")?.to_ascii_lowercase();
    Ok(Some(Update { version: version.into(), size: asset.size, sha256, url: asset.browser_download_url }))
}

/// L'ultima versione pubblicata, se è più recente di quella in uso.
pub fn check(current: &str) -> Result<Option<Update>> {
    let release = agent()
        .get(LATEST)
        .header("Accept", "application/vnd.github+json")
        .call()
        .and_then(|mut r| r.body_mut().read_json::<Release>())
        .context("GitHub non risponde")?;
    newer(release, current)
}

/// Copia l'installatore in `out` e controlla che sia quello pubblicato. `None` se interrotto.
fn receive(update: &Update, mut from: impl Read, out: &mut impl Write, task: &Task) -> Result<Option<()>> {
    let mut hash = Sha256::new();
    let mut done = 0u64;
    let mut buf = vec![0; 64 * 1024];
    loop {
        if task.cancelled() {
            return Ok(None);
        }
        let n = from.read(&mut buf).context("scaricamento interrotto")?;
        if n == 0 {
            break;
        }
        done += n as u64;
        ensure!(done <= update.size, "il file scaricato è più grande del previsto");
        hash.update(&buf[..n]);
        out.write_all(&buf[..n])?;
        task.progress("download", done, update.size);
    }
    let found: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if done != update.size || found != update.sha256 {
        bail!("il file scaricato è incompleto o diverso da quello pubblicato");
    }
    Ok(Some(()))
}

/// Scarica l'installatore in `dir`, svuotandola prima. `None` se interrotto.
pub fn download(update: &Update, dir: &Path, task: &Task) -> Result<Option<PathBuf>> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir)?;
    // Il nome definitivo arriva solo dopo il controllo.
    let part = dir.join("scaricamento.part");
    let body = agent().get(&update.url).call().context("GitHub non risponde")?.into_body().into_reader();
    let mut file = std::fs::File::create(&part)?;
    let received = receive(update, body, &mut file, task).and_then(|r| {
        file.sync_all()?;
        Ok(r)
    });
    drop(file);
    if !matches!(received, Ok(Some(()))) {
        let _ = std::fs::remove_file(&part);
    }
    if received?.is_none() {
        return Ok(None);
    }
    let path = dir.join(format!("DeMess_{}_x64-setup.exe", update.version));
    std::fs::rename(&part, &path)?;
    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn release(tag: &str, digest: Option<&str>) -> Release {
        let asset = Asset {
            name: "DeMess_x64-setup.exe".into(),
            size: 3,
            digest: digest.map(Into::into),
            browser_download_url: "https://example.com/setup.exe".into(),
        };
        Release { tag_name: tag.into(), assets: vec![asset] }
    }

    #[test]
    fn propone_solo_versioni_piu_recenti() {
        let found = |tag, current| newer(release(tag, Some("sha256:AB")), current).unwrap().map(|u| u.version);
        assert_eq!(found("v0.1.10", "0.1.9").as_deref(), Some("0.1.10"));
        assert_eq!(found("v0.2.0", "0.1.99").as_deref(), Some("0.2.0"));
        assert_eq!(found("v0.1.10", "0.1.10"), None);
        assert_eq!(found("v0.1.10", "0.1.11"), None);
        assert!(newer(release("prova", Some("sha256:AB")), "0.1.0").is_err());
        assert!(newer(release("v0.1.10", None), "0.1.9").is_err());
        assert!(newer(Release { tag_name: "v0.1.10".into(), assets: vec![] }, "0.1.9").is_err());
    }

    #[test]
    fn accetta_solo_il_file_pubblicato() {
        // Impronta di "abc".
        let sha256 = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let update = Update { version: "0.1.10".into(), size: 3, sha256: sha256.into(), url: String::new() };
        let cancel = AtomicBool::new(false);
        let task = Task { report: &|_| {}, cancel: &cancel };
        let run = |bytes: &[u8]| receive(&update, bytes, &mut vec![], &task);
        assert!(run(b"abc").unwrap().is_some());
        assert!(run(b"abd").is_err());
        assert!(run(b"ab").is_err());
        assert!(run(b"abcd").is_err());
        cancel.store(true, Ordering::Relaxed);
        assert!(run(b"abc").unwrap().is_none());
    }

    /// Usa la rete: `cargo test -p demess-core update -- --ignored`.
    #[test]
    #[ignore]
    fn scarica_davvero_l_ultima_release() {
        let dir = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let update = check("0.0.0").unwrap().unwrap();
        let path = download(&update, dir.path(), &Task { report: &|_| {}, cancel: &cancel }).unwrap().unwrap();
        assert_eq!(std::fs::metadata(path).unwrap().len(), update.size);
        assert!(check(&update.version).unwrap().is_none());
    }
}
