#!/usr/bin/env python3
"""Prepare a serving-only bridge for a reviewed migration prefix.

Run from a checkout with the selected base commit available. This tool
only creates a new source directory. It never connects to a database.
"""

import argparse
from hashlib import sha384
from pathlib import Path
import subprocess
import tarfile
import tempfile


ROOT = Path(__file__).resolve().parent.parent
BASE = "d914742ba1c0c0c609d44696d78476088d3ed2ce"
CANDIDATE = "23d358b6411e0ae2f76e10bab3098c86969817b7"
# The earlier 0.4.15 candidate already carries migrations through 0534.
FIRST_ADDITION = {BASE: 504, CANDIDATE: 535}
MIGRATIONS = Path("crates/storage/migrations")
# SQLx uses SHA-384 of the exact SQL bytes. Do not discover or accept new
# versions at build time. Each change needs a separate compatibility review.
APPROVED = {
    "0504_platform_basic_guardrail_mode.sql": "2eea8931178c16e2bec97f16688b77715d3e5bb8616497fb50ee8a7bec3bf6c6d485ebca4f487628c2ea22e30de51ee3",
    "0531_stream_activity.sql": "17b8003d4b0e50358f326f3924863657c6ae394112c483d12f67393b9a1e1fc707d46d919563697bea7ef93a19f28b92",
    "0532_filter_revision.sql": "604dc956fd117793100b9b88f660645b9b88c599e9e946159458da42396c08e550f774910023cc408030059e895d440f",
    "0533_image_delivery_evidence.sql": "3134494f23f54f8ccc2cb809c1b7ed78c32c054f2d42431e592c777c3eec41c83c655c97e169c8fb804b96681b2ecc82",
    "0534_managed_route_evidence.sql": "f7c0f7840bcff269f027fe71b307c9616112a5366196d939a267ead75b01e65509cc583bff4698099b7f2ff5d5bdf1a7",
    "0535_service_policies.sql": "2c8cb48ecfaa1701529a363d08bf726822492fe35956ef4215755f71656edc1fe57d2152191226c581a5f2fdef4b91e3",
    "0536_catalog_evidence.sql": "2604abcada43eef9a754cd0998bb39b881ad79fca81207cdd381f6b12f2d0aa2cddfd17006b6098b22b5b59cfd817511",
}

CONNECT = """        // Never migrate from the serving bridge, even on a fresh database.
        let store = Self::from_pool(pool);
        store.require_bridge_schema().await?;
        Ok(store)
    }

"""

VALIDATOR = """        self.check_receipts(false).await
    }

    /// The bridge is only for serving requests. Offline inspections still
    /// require the exact embedded set, including all baseline checksums.
    pub async fn require_bridge_schema(&self) -> Result<(), StoreError> {
        self.check_receipts(true).await
    }

    async fn check_receipts(&self, serving: bool) -> Result<(), StoreError> {
"""

PREFIX = """        let applied = if serving {
            // Accept only contiguous prefixes in SQLx application order.
            // The historical gap at 0504 is below the installed high-water mark.
            const ADDITIONS: &[(i64, &str)] = &[
@APPROVED@
            ];
            let mut next = ADDITIONS.iter().peekable();
            let mut baseline = Vec::with_capacity(applied.len());
            for row @ (version, success, _) in applied {
                if let Some((expected, digest)) = next.peek()
                    && version == *expected
                {
                    use std::fmt::Write;
                    let mut actual = String::with_capacity(row.2.len() * 2);
                    for byte in &row.2 {
                        write!(&mut actual, "{byte:02x}").map_err(|_| StoreError::Conflict)?;
                    }
                    if !success || actual.as_str() != *digest {
                        return Err(StoreError::Conflict);
                    }
                    next.next();
                } else {
                    baseline.push(row);
                }
            }
            baseline
        } else {
            applied
        };
"""


def digests(directory: Path) -> dict[str, str]:
    return {p.name: sha384(p.read_bytes()).hexdigest() for p in directory.glob("*.sql")}


def prepare(destination: Path, base: str) -> None:
    if destination.exists() or destination.is_symlink():
        raise SystemExit("Choose an unused destination.")
    if destination.resolve().is_relative_to(ROOT):
        raise SystemExit("Choose a directory outside this checkout.")
    with tempfile.TemporaryDirectory(dir=destination.parent) as work:
        source = Path(work) / "bridge"
        source.mkdir(mode=0o700)
        extract_and_patch(source, base)
        if destination.exists() or destination.is_symlink():
            raise SystemExit("The destination is already in use.")
        source.rename(destination)
    print(f"Prepared the serving bridge for {base}. Use a distinct artifact name and retain the original.")


def extract_and_patch(destination: Path, base: str) -> None:
    with tempfile.TemporaryFile() as source:
        subprocess.run(
            ["git", "--no-replace-objects", "archive", "--format=tar", base],
            cwd=ROOT, stdout=source, check=True,
        )
        source.seek(0)
        with tarfile.open(fileobj=source) as bundle:
            bundle.extractall(destination, filter="data")

    baseline = digests(destination / MIGRATIONS)
    additions = {k: v for k, v in APPROVED.items() if int(k[:4]) >= FIRST_ADDITION[base]}
    expected = baseline | additions
    if (
        baseline.keys() & additions.keys()
        or digests(ROOT / MIGRATIONS) != expected
        or not APPROVED.items() <= expected.items()
    ):
        raise SystemExit("Unreviewed migration set. Do not build or deploy this directory.")

    storage = destination / "crates/storage/src/lib.rs"
    routes = destination / "apps/gateway/src/web/routes.rs"
    code = storage.read_text()
    start = code.index('        let skip_migrations = std::env::var("NIU_SKIP_STARTUP_MIGRATIONS")')
    end = code.index("    /// Explicit migration job entrypoint", start)
    code = code[:start] + CONNECT + code[end:]
    start = code.index("        let applied: Vec<(i64, bool, Vec<u8>)> = sqlx::query_as(")
    end = code.index("        let expected: Vec<_> = MIGRATOR", start)
    approved = "\n".join(
        f'                ({int(name.split("_")[0])}, "{digest}"),'
        for name, digest in additions.items()
    )
    storage.write_text(
        code[:start] + VALIDATOR + code[start:end]
        + PREFIX.replace("@APPROVED@", approved) + code[end:]
    )
    code = routes.read_text()
    if code.count(".require_current_inspection_schema()") != 1:
        raise SystemExit("Unexpected readiness implementation. Do not use this directory.")
    routes.write_text(code.replace(".require_current_inspection_schema()", ".require_bridge_schema()"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path, help="new source directory outside your checkout")
    parser.add_argument("--base-commit", choices=tuple(FIRST_ADDITION), default=BASE,
                        help="Reviewed source commit matching the running gateway (default 0.4.14)")
    args = parser.parse_args()
    prepare(args.destination, args.base_commit)
