# Flutto release lifecycle check (Windows x64)

Use a trusted previous stable setup and a newer no-Labs release directory.
From the repo root, run the preflight in 64-bit Windows PowerShell:

~~~powershell
.\tools\test-isark-sandbox.ps1 -Previous .\target\flutto-dist-36\package\flutto-0.14.0-setup.exe -Version 0.14.1
~~~

Replace both versions for the next release. The candidate is read from dist
(or -Directory) by test-isark-release.ps1. The old setup may lack its SHA256
sidecar, in which case verify its origin independently. For signed builds set
FLUTTO_CERT_SHA1 and add -RequireSignature to require that publisher for both.

Append -Run after enabling Sandbox and rebooting. Leave the window open until
the report appears, then close it to discard the guest. Each run uses a fresh
target\sandbox\<id> folder. The guest can read input and write results only
among the mapped host folders. Networking and clipboard redirection are disabled.
Treat logs as untrusted data. Do not launch the guest script on the host.

The test uses current-user Inno Setup, first launch, a synthetic profile,
folder and Win+E registration, upgrade while running, version/hash checks,
uninstall retaining preferences, reinstall, then full removal. Inspect
results\result.json, steps.log, shell snapshots and installer logs. A timeout
or failed check is an error. Close the guest before retrying with a new run.
This does not test the online update feed, physical keys or USB devices,
SmartScreen reputation, or a machine-wide administrator installation.

Run twice in separate fresh sandboxes. First use -Run for the full lifecycle,
then use -Run -ImmediateRemoval to uninstall as soon as the reinstalled window
appears, before the profile watcher is necessarily ready. Both runs must pass.
A successful uninstaller exit alone does not prove that the helper stopped.
Check processes.txt and remaining.txt if a run fails. The standard run waits
for the profile owner marker, and both runs check that the Windows shell can
open a new folder in Explorer after cleanup.

The configuration uses 6144 MB, disables virtual GPU and video input, and
leaves host display settings alone. The settings fixture starts from the
previous application's saved schema. The expected network thumbnail setting
accounts for the one-time migration to settings schema 4.

## Upstream Arke coexistence (x64, user install)

Download the official arke-0.14.1-setup.exe from
https://github.com/Koimsurai/Arke/releases/tag/v0.14.1 and put it in target.
The runner pins this asset by its GitHub release SHA256. Use the version of
the candidate in dist for -Version. Run one case at a time, closing the
disposable guest after each report. Never run the guest scripts on the host.

~~~powershell
.\tools\test-isark-sandbox.ps1 -Previous target\arke-0.14.1-setup.exe -Version 0.14.1 -RemoveFirst Flutto -DirectCoexist -Run
.\tools\test-isark-sandbox.ps1 -Previous target\arke-0.14.1-setup.exe -Version 0.14.1 -RemoveFirst Arke -DirectCoexist -Run
.\tools\test-isark-sandbox.ps1 -Previous target\arke-0.14.1-setup.exe -Version 0.14.1 -RemoveFirst Flutto -Run
.\tools\test-isark-sandbox.ps1 -Previous target\arke-0.14.1-setup.exe -Version 0.14.1 -RemoveFirst Arke -Run
~~~

Every case starts with Arke handling folders and Win+E. Flutto starts with
integration off. Tests set saved preferences before launching each app,
open uniquely named folders through the Windows shell and send Win+E
inside the guest. Leave the guest desktop alone while the probes run.
The expected owner is the most recently registered app still opted in.
The Win+E check records the foreground process, so inspect probes.log
alongside states.jsonl when an app was already in the foreground.

DirectCoexist tests both search services, AutoPlay machine metadata
registration and removal, then uninstall order without extra toggles.
The Arke-first removal run seeds mixed-case Flutto.exe commands and checks
that only removing Flutto clears them and its machine metadata.
It does not attach a USB device or change the per-user AutoPlay choice.
The two other runs switch folder handling separately from Win+E, release
and reclaim ownership, restart the upstream app and disable both before
re-enabling and removing them. Any mismatch fails the run after the
remaining independent checks finish. See issues.log for details.
