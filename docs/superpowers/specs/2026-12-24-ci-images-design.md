# Prebuilt images from GitHub Actions: design

**Why:** so someone can try Freestar without building it (the Docker setup and about 10 GB of kernel and root build trees).

**What they get:** `root-<version>.sqfs`, `zImage-<version>` (the kernel with the Freestar initramfs) and `SHA256SUMS`. No ZWO file. They still
back up their scope, put the kernel into their own stock `boot.img`, and run `os/dev/install-dev.sh`. The first install needs no signature.

**Triggers and where it lands**
- Started by hand on `main`: a public **pre-release**, tagged `build-<version>` (never a `v*` tag, which the version is counted from).
- Started by hand on another ref, or the label `build` put on a pull request: files attached to the run only. Unreviewed code is never released.
  Pushing more to a labeled pull request does not rebuild; put the label on again.

**Approaches:** a pre-release (stays, no GitHub login, public) or run artifacts (login, expire) or both by trigger. **Both, chosen** (2026-12-24).

**Safety:** `pull_request`, never `pull_request_target`; no secrets; only the publishing job can write, and it runs no code from the build.

**Checks:** the Python tests, and `cargo test` and `clippy` for each daemon, run on every pull request (when opened and on each push) and on a manual
start; nothing is published unless they pass (added 2026-12-24).

**Known limit:** the image trusts the owner's release key, so a tryer cannot make signed updates of their own; they update by running the install
script again. Signed update packages from CI are deferred (the private key would have to be a GitHub secret).

**Source:** the release notes name the commit; the patched kernel, Wi-Fi and exFAT sources are attached to the release; the other inputs are
public and pinned (Debian snapshot, Cargo locks, MPP).

**Proof:** a labeled pull request builds; its files match their checksums. Installing a CI build on the unit comes before the README recommends it.
