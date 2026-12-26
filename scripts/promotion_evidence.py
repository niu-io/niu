"""Validate private deployment and client artifacts on the release owner's machine."""
from datetime import datetime, timezone
from hashlib import sha256
import json
from pathlib import Path
import re
import subprocess

CLIENTS = frozenset({"decken", "supen", "claude-code", "codex-cli"})


def timestamp(value):
    at = datetime.fromisoformat(value.replace("Z", "+00:00"))
    if at.tzinfo is None:
        raise ValueError("Missing time zone")
    return at


def artifact(root, entry, *, document=False):
    """Only read files within the explicitly supplied private bundle."""
    relative = Path(entry["artifact"])
    path = (root / relative).resolve(strict=True)
    if (relative.is_absolute() or not path.is_relative_to(root)
            or not path.is_file() or path.stat().st_size == 0):
        raise ValueError("Missing artifact")
    digest = sha256()
    with path.open("rb") as handle:
        if document:
            raw = handle.read(1_048_577)
            if len(raw) > 1_048_576:
                raise ValueError("Oversized receipt")
            digest.update(raw)
        else:
            for chunk in iter(lambda: handle.read(65536), b""):
                digest.update(chunk)
    if digest.hexdigest() != entry["sha256"]:
        raise ValueError("Artifact digest mismatch")
    return json.loads(raw) if document else digest.hexdigest()


def verify_promotion(gate, rows, directory, image):
    """Require four independent runs even if a selected scope omits a client."""
    if not directory or not image or not re.fullmatch(r"sha256:[0-9a-f]{64}", image):
        return "Provide --evidence-dir and the expected --image-digest for the staging deployment."
    try:
        root = directory.resolve(strict=True)
        commit = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
        if gate["candidate"]["core"] != commit:
            return "The selected candidate differs from the checked-out commit."
        deployed = artifact(root, gate["deployment"], document=True)
        start = timestamp(deployed["deployed_at"])
        end = timestamp(deployed["observed_at"])
        now = datetime.now(timezone.utc)
        if (deployed["environment"] != "staging" or deployed["core"] != commit
                or deployed["image_digest"] != image or not deployed["deployment_id"]
                or not start <= end <= now < timestamp(deployed["valid_until"])):
            return "Missing, stale or mismatched staging deployment readback."
        verified, attempts = set(), {}
        for _, result, case in rows:
            if result != "GREEN":
                continue
            for record in case["metadata"]["evidence"]:
                client = record.get("client")
                if client not in CLIENTS or record["kind"] != "hosted-e2e":
                    continue
                receipt = artifact(root, record, document=True)
                if (receipt["client"] != client or not receipt["version"].strip()
                        or receipt["candidate"] != gate["candidate"]
                        or receipt["deployment_id"] != deployed["deployment_id"]
                        or receipt["image_digest"] != image
                        or not start <= timestamp(receipt["at"]) <= end
                        or timestamp(record["at"]) != timestamp(receipt["at"])
                        or receipt["live"] is not True or receipt["verified"] is not True
                        or (client in {"claude-code", "codex-cli"} and receipt["unmodified"] is not True)):
                    return "Invalid client receipt for " + client
                attempt = receipt["attempt_id"].strip()
                if not attempt or attempts.setdefault(attempt, record["sha256"]) != record["sha256"]:
                    return "Missing attempt or conflicting client receipts."
                # Identical prompts and answers are valid across clients. Bind the
                # independent usage and accounting readbacks to the actual attempt.
                if receipt["usage"]["sha256"] == receipt["ledger"]["sha256"]:
                    return "Provide independent usage and accounting readbacks for " + client
                for field in ("request", "result"):
                    artifact(root, receipt[field])
                for field in ("usage", "ledger"):
                    readback = artifact(root, receipt[field], document=True)
                    if readback["attempt_id"] != attempt:
                        return "Mismatched " + field + " evidence for " + client
                verified.add(client)
        if CLIENTS - verified:
            return "Missing current client evidence for " + ", ".join(sorted(CLIENTS - verified))
    except (OSError, subprocess.CalledProcessError, KeyError, TypeError, ValueError,
            AttributeError, RuntimeError, OverflowError, RecursionError):
        return "Could not verify private deployment or client artifacts. Check the bundle and hashes."
    return None
