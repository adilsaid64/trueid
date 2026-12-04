use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    process::Command,
};

const MODEL_DIR: &str = "/var/lib/trueid/models";

fn download(url: &str, dest: &Path) -> Result<(), String> {
    if dest.exists() {
        let meta = fs::metadata(dest).map_err(|e| format!("stat {}: {e}", dest.display()))?;
        if meta.len() > 0 {
            println!("Model already exists: {}", dest.display());
            return Ok(());
        }
        // Zero-length leftover from a failed prior download — replace it.
        let _ = fs::remove_file(dest);
    }

    println!("Downloading {}...", dest.display());

    let tmp = dest.with_extension("partial");
    let _ = fs::remove_file(&tmp);

    download_to(&tmp, url)?;

    let meta = fs::metadata(&tmp).map_err(|e| format!("stat partial download: {e}"))?;
    if meta.len() == 0 {
        let _ = fs::remove_file(&tmp);
        return Err(format!("downloaded empty file for {}", dest.display()));
    }

    // Durability: flush the temp file, rename into place, then sync the directory.
    {
        let file = File::open(&tmp).map_err(|e| format!("open partial: {e}"))?;
        file.sync_all()
            .map_err(|e| format!("sync partial download: {e}"))?;
    }
    fs::rename(&tmp, dest).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("install model {}: {e}", dest.display())
    })?;
    if let Some(parent) = dest.parent() {
        let dir = File::open(parent).map_err(|e| format!("open model dir: {e}"))?;
        dir.sync_all()
            .map_err(|e| format!("sync model dir: {e}"))?;
    }

    Ok(())
}

fn download_to(tmp: &Path, url: &str) -> Result<(), String> {
    if Command::new("curl").arg("--version").output().is_ok() {
        let status = Command::new("curl")
            .args(["-L", "--fail", "--retry", "3", "-o"])
            .arg(tmp)
            .arg(url)
            .status()
            .map_err(|e| format!("failed to run curl: {e}"))?;
        if status.success() {
            return Ok(());
        }
        let _ = fs::remove_file(tmp);
        return Err(format!("curl failed for {url}"));
    }

    if Command::new("wget").arg("--version").output().is_ok() {
        let status = Command::new("wget")
            .args(["-O"])
            .arg(tmp)
            .arg(url)
            .status()
            .map_err(|e| format!("failed to run wget: {e}"))?;
        if status.success() {
            return Ok(());
        }
        let _ = fs::remove_file(tmp);
        return Err(format!("wget failed for {url}"));
    }

    Err("Neither curl nor wget is installed".into())
}

pub fn get_models() -> Result<(), String> {
    // Require root (since writing to /var/lib)
    if unsafe { libc::geteuid() } != 0 {
        return Err("Please run with sudo".into());
    }

    fs::create_dir_all(MODEL_DIR).map_err(|e| format!("failed to create model dir: {e}"))?;

    download(
        "https://github.com/opencv/opencv_zoo/raw/main/models/face_detection_yunet/face_detection_yunet_2023mar.onnx",
        &PathBuf::from(format!("{MODEL_DIR}/face_detection_yunet_2023mar.onnx")),
    )?;

    download(
        "https://huggingface.co/immich-app/buffalo_l/resolve/main/recognition/model.onnx",
        &PathBuf::from(format!("{MODEL_DIR}/face_embedding.onnx")),
    )?;

    println!("Models installed in {MODEL_DIR}");

    Ok(())
}
