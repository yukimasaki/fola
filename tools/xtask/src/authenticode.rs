// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Windows publisher identity. Use a certificate in CurrentUser\My, never a PFX in the tree.
use anyhow::{Context as _, Result, ensure};
use std::{
    path::{Path, PathBuf},
    process::Command,
};

pub(super) struct Signer {
    tool: PathBuf,
    thumb: String,
    timestamp: String,
}

impl Signer {
    pub(super) fn configured() -> Result<Option<Self>> {
        let Some(thumb) = std::env::var_os("FLUTTO_CERT_SHA1") else {
            ensure!(
                std::env::var_os("FLUTTO_REQUIRE_SIGNING").is_none(),
                "FLUTTO_CERT_SHA1 required"
            );
            return Ok(None);
        };
        let thumb = thumb
            .into_string()
            .map_err(|_invalid_id| anyhow::anyhow!("invalid certificate ID"))?;
        ensure!(
            thumb.len() == 40 && thumb.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid certificate ID"
        );
        let tool = PathBuf::from(
            std::env::var_os("FLUTTO_SIGNTOOL").context("set FLUTTO_SIGNTOOL to signtool.exe")?,
        );
        ensure!(
            tool.is_absolute() && tool.is_file() && !tool.to_string_lossy().contains(['"', '$']),
            "invalid SignTool path"
        );
        let timestamp = std::env::var("FLUTTO_TIMESTAMP_URL").context("set FLUTTO_TIMESTAMP_URL")?;
        ensure!(
            timestamp.starts_with("https://")
                && timestamp.len() > 8
                && timestamp
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b":/._-".contains(&b)),
            "invalid timestamp URL"
        );
        Ok(Some(Self {
            tool,
            thumb,
            timestamp,
        }))
    }

    fn args(&self) -> [&str; 11] {
        [
            "sign",
            "/sha1",
            &self.thumb,
            "/fd",
            "SHA256",
            "/tr",
            &self.timestamp,
            "/td",
            "SHA256",
            "/s",
            "My",
        ]
    }

    pub(super) fn sign(&self, exe: &Path) -> Result<()> {
        ensure!(
            Command::new(&self.tool)
                .args(self.args())
                .arg(exe)
                .status()?
                .success(),
            "Authenticode signing failed"
        );
        self.verify(exe)
    }

    pub(super) fn setup(&self, cmd: &mut Command) {
        cmd.arg("/DFluttoAuthenticode=1").arg(format!(
            "/SFluttoSign=$q{}$q {} $f",
            self.tool.display(),
            self.args().join(" ")
        ));
    }

    pub(super) fn verify(&self, exe: &Path) -> Result<()> {
        ensure!(
            Command::new(&self.tool)
                .args(["verify", "/pa", "/all", "/tw"])
                .arg(exe)
                .status()?
                .success(),
            "Authenticode verification failed for {}",
            exe.display()
        );
        // Verify the expected publisher as well as the Windows trust chain.
        let check = Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command",
            "$s=Get-AuthenticodeSignature -LiteralPath $env:FLUTTO_VERIFY_FILE; if ($s.Status -ne 'Valid' -or $s.SignerCertificate.Thumbprint -ne $env:FLUTTO_CERT_SHA1 -or !$s.TimeStamperCertificate) {exit 1}"])
            .env("FLUTTO_VERIFY_FILE", exe).status()?;
        ensure!(check.success(), "publisher or timestamp mismatch");
        Ok(())
    }
}
