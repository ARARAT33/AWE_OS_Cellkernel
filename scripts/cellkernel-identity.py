#!/usr/bin/env python3
"""Cellkernel 33ID enrollment producer (host-side operator tool).

Cellkernel is an independent kernel; it has no runtime dependency on
33ID, AWENET, or AWEOS, and this tool does not add one. It is the
host-side producer slice for the 33ID one-account aggregation
contract v1 (33ID- IDENTITY/ACCOUNT-AGGREGATION-CONTRACT.md): the
same real Ed25519 producer the other programs have, for the
contract's `AWE_OS_Cellkernel`/`cellkernel-node` enrollment pair.
The kernel itself does not run this; an operator runs it on a host
to give a Cellkernel node a locally persisted identity key plus a
separate account-root key, both 0600 in an operator-chosen state
directory (never inside this repository by default, never silently
reminted when corrupt or half-present).

  init             create node + account-root keys (once)
  show             print the verified public record
  announce         signed peer-identity announcement
                   (AWE_OS_Cellkernel, local-unapproved: key
                   possession only)
  account-manifest one-account manifest enrolling Cellkernel under
                   the local account root; AWENET/AWEOS/33ID-
                   honestly missing, linked-local-only, approved 0
  invite           account-holder side of the enrollment exchange:
                   root-signed invite for another project plus this
                   node holder enrollment for the same window
  bundle           invited side: verify an invite for
                   AWE_OS_Cellkernel and a covering node
                   announcement, then sign the link consent with
                   the node key
  assemble         holder countersign: re-validate invite + bundle
                   + holder enrollments, sign with the account
                   root, emit only a manifest that passes the
                   aggregation rules re-implemented here

Enrolling the node identity proves key possession and consent to
link only. It is not approval of any account and is not
authentication. Every emitted record is re-validated before
printing; any defect fails closed with nothing emitted. Consumers
still re-verify with the 33ID checker
(tools/account-aggregation-check.mjs), which is authoritative.

Stdlib only. Ed25519 signing reuses the RFC 8032 implementation in
sign_kernel_ewi.py (same directory); verification is implemented
here against the same curve parameters. Signing is pure Python and
slow by design; this is an operator tool, not a signing service.

Usage:
  python3 scripts/cellkernel-identity.py init --state-dir DIR
  python3 scripts/cellkernel-identity.py <show|announce|account-manifest>
       --state-dir DIR [--ttl-sec N] [--now-epoch N]
  python3 scripts/cellkernel-identity.py invite --state-dir DIR
       --project PROJECT [--ttl-sec N] [--now-epoch N]
  python3 scripts/cellkernel-identity.py bundle --state-dir DIR
       --invite invite.json --announcement announcement.json
       [--now-epoch N]
  python3 scripts/cellkernel-identity.py assemble --state-dir DIR
       --invite invite.json --bundle bundle.json
       --holder-enrollments holder.json [--now-epoch N]
"""

import argparse
import base64
import hashlib
import json
import os
import re
import secrets
import stat
import sys
import time
from datetime import datetime, timezone
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from sign_kernel_ewi import _B, _D, _I, _L, _Q, _edwards
from sign_kernel_ewi import ed25519_public_key, ed25519_sign

PROJECT = "AWE_OS_Cellkernel"
SUBJECT = "cellkernel-node"
PROJECT_SUBJECTS = {
    "AWENET": "awenet-peer",
    "AWEOS": "aweos-device",
    "AWE_OS_Cellkernel": "cellkernel-node",
    "33ID-": "33id-governance",
}
PROJECT_ORDER = ["AWENET", "AWEOS", "AWE_OS_Cellkernel", "33ID-"]
MAX_TTL_SEC = 7 * 24 * 3600
MIN_EPOCH, MAX_EPOCH = 0, 253402300799
ANNOUNCEMENT_NOTE = (
    "Self-signed identity announcement. local-unapproved: no party has "
    "approved this peer/device; this is not authentication of any account."
)
ACCOUNT_NOTE = (
    "One-account aggregation manifest. linked-local-only: linking proves "
    "key possession and consent to link only; no party has approved this "
    "account and this is not authentication of any account."
)
INVITE_NOTE = (
    "Account enrollment invite. linked-local-only: this invite asks one "
    "program identity to consent to link under this account; it is not "
    "approval, not authentication, and enrolls nothing by itself."
)
BUNDLE_NOTE = (
    "Account enrollment bundle. linked-local-only: the enrollment key "
    "consents to link under the named account for the invite window "
    "only; no party has approved this account and this is not "
    "authentication of any account."
)
RECORD_KIND = "cellkernel-node-identity"
RECORD_FIELDS = ["version", "kind", "algorithm", "identityId", "publicKey",
                 "accountId", "accountPublicKey", "status", "approval",
                 "createdAt", "note"]
RECORD_NOTE = (
    "Local Cellkernel node identity and account root. Key possession "
    "and consent to link only; no party has approved this account, "
    "and this is not authentication of any account."
)
ID_RE = re.compile(r"^33id:ed25519:[A-Za-z0-9_-]{43}$")
KEY_RE = re.compile(r"^[A-Za-z0-9_-]{43}$")
SIG_RE = re.compile(r"^[A-Za-z0-9_-]{86}$")
CAPABILITY_RE = re.compile(r"^[a-z0-9][a-z0-9._/-]{0,63}$")
SCOPE_RE = re.compile(r"^[A-Za-z0-9._:/-]{1,64}$")
AUDIENCE = "https://33id.awe/local-device-approval"


class IdentityError(Exception):
    pass


# --- encoding helpers -------------------------------------------------------

def b64url(raw: bytes) -> str:
    return base64.urlsafe_b64encode(raw).rstrip(b"=").decode("ascii")


def is_canonical_b64url(value, byte_length=None) -> bool:
    if not isinstance(value, str) or not re.fullmatch(r"[A-Za-z0-9_-]+", value):
        return False
    try:
        raw = base64.urlsafe_b64decode(value + "=" * (-len(value) % 4))
    except Exception:
        return False
    if byte_length is not None and len(raw) != byte_length:
        return False
    return b64url(raw) == value


def decode_b64url(value: str) -> bytes:
    return base64.urlsafe_b64decode(value + "=" * (-len(value) % 4))


def identity_id_for(public_key_b64url: str):
    if not is_canonical_b64url(public_key_b64url, 32):
        return None
    digest = hashlib.sha256(decode_b64url(public_key_b64url)).digest()
    return "33id:ed25519:" + b64url(digest)


def iso_of(epoch: int) -> str:
    return datetime.fromtimestamp(epoch, timezone.utc).strftime(
        "%Y-%m-%dT%H:%M:%SZ")


def is_int(value) -> bool:
    return isinstance(value, int) and not isinstance(value, bool)


# --- Ed25519 verification (RFC 8032, cofactorless equation) -----------------

def _decode_point(encoded: bytes):
    if len(encoded) != 32:
        return None
    y = int.from_bytes(encoded, "little") & ((1 << 255) - 1)
    sign_bit = encoded[31] >> 7
    if y >= _Q:
        return None
    # x^2 = (y^2 - 1) / (d*y^2 + 1)
    xx = (y * y - 1) * pow(_D * y * y + 1, _Q - 2, _Q) % _Q
    x = pow(xx, (_Q + 3) // 8, _Q)
    if (x * x - xx) % _Q != 0:
        x = (x * _I) % _Q
    if (x * x - xx) % _Q != 0:
        return None
    if x == 0 and sign_bit:
        return None
    if (x & 1) != sign_bit:
        x = _Q - x
    return x, y


def _scalarmult_fast(point, scalar):
    # Iterative double-and-add over the same Edwards addition; the
    # recursive helper in sign_kernel_ewi is fine for one signature
    # but verification runs it several times per record.
    result = (0, 1)
    addend = point
    while scalar:
        if scalar & 1:
            result = _edwards(result, addend)
        addend = _edwards(addend, addend)
        scalar >>= 1
    return result


def ed25519_verify(public_key: bytes, message: bytes, signature: bytes) -> bool:
    if len(public_key) != 32 or len(signature) != 64:
        return False
    point_a = _decode_point(public_key)
    point_r = _decode_point(signature[:32])
    if point_a is None or point_r is None:
        return False
    s_value = int.from_bytes(signature[32:], "little")
    if s_value >= _L:
        return False
    challenge = int.from_bytes(
        hashlib.sha512(signature[:32] + public_key + message).digest(),
        "little") % _L
    # [S]B == R + [H]A
    return _scalarmult_fast(_B, s_value) == _edwards(
        point_r, _scalarmult_fast(point_a, challenge))


def verify_signature(payload: str, signature_b64url, public_key_b64url) -> bool:
    if not is_canonical_b64url(signature_b64url, 64):
        return False
    if not is_canonical_b64url(public_key_b64url, 32):
        return False
    return ed25519_verify(decode_b64url(public_key_b64url),
                          payload.encode("utf-8"),
                          decode_b64url(signature_b64url))


# --- key material / state ---------------------------------------------------

class KeyMaterial:
    def __init__(self, seed: bytes):
        if len(seed) != 32:
            raise IdentityError("Ed25519 seed must be 32 bytes")
        self._seed = seed
        self.public_key = b64url(ed25519_public_key(seed))
        self.identity_id = identity_id_for(self.public_key)

    def sign(self, payload: str) -> str:
        return b64url(ed25519_sign(self._seed, payload.encode("utf-8")))


def _paths(state_dir):
    state_dir = Path(state_dir)
    return {
        "dir": state_dir,
        "node_key": state_dir / "node.key.hex",
        "account_key": state_dir / "account-root.key.hex",
        "record": state_dir / "cellkernel-identity.json",
    }


def _assert_not_symlink(path, label):
    if path.is_symlink():
        raise IdentityError(
            f"{label} is a symlink ({path}); refusing to trust it (fail-closed)")


def init_state(state_dir, now_epoch=None):
    p = _paths(state_dir)
    _assert_not_symlink(p["dir"], "cellkernel state directory")
    for path, label in [(p["node_key"], "node key"),
                        (p["account_key"], "account root key"),
                        (p["record"], "node record")]:
        _assert_not_symlink(path, label)
        if path.exists():
            raise IdentityError(
                f"cellkernel identity already exists in {state_dir} "
                f"({label} present); refusing to overwrite or remint")
    p["dir"].mkdir(parents=True, exist_ok=True, mode=0o700)
    _assert_not_symlink(p["dir"], "cellkernel state directory")
    os.chmod(p["dir"], 0o700)
    node = KeyMaterial(secrets.token_bytes(32))
    account_root = KeyMaterial(secrets.token_bytes(32))
    record = {
        "version": 1, "kind": RECORD_KIND, "algorithm": "Ed25519",
        "identityId": node.identity_id, "publicKey": node.public_key,
        "accountId": account_root.identity_id,
        "accountPublicKey": account_root.public_key,
        "status": "local-unapproved", "approval": "not-approved",
        "createdAt": iso_of(now_epoch if now_epoch is not None
                            else int(time.time())),
        "note": RECORD_NOTE,
    }
    created = []
    try:
        # Exclusive-create so a concurrent init can never be overwritten.
        # Seeds are stored as hex text; the file is the secret.
        for path, key in [(p["node_key"], node),
                          (p["account_key"], account_root)]:
            fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
            created.append(path)
            with os.fdopen(fd, "w", encoding="ascii") as fh:
                fh.write(key._seed.hex() + "\n")
        fd = os.open(p["record"], os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o644)
        created.append(p["record"])
        with os.fdopen(fd, "w", encoding="utf-8") as fh:
            fh.write(json.dumps(record, indent=2) + "\n")
    except Exception as exc:
        for path in created:
            path.unlink(missing_ok=True)
        raise IdentityError(
            f"cellkernel identity creation failed, nothing kept: {exc}")
    return load_state(state_dir)


def _load_key(path, label):
    _assert_not_symlink(path, label)
    if not path.exists():
        raise IdentityError(
            f"{label} missing at {path}; refusing to remint a "
            "replacement identity (fail-closed; run init in a fresh state dir)")
    if os.name != "nt":
        mode = stat.S_IMODE(path.stat().st_mode)
        if mode != 0o600:
            raise IdentityError(
                f"{label} permissions are {mode:o}, expected 600; "
                "refusing to trust this identity")
    text = path.read_text(encoding="ascii", errors="strict").strip()
    if not re.fullmatch(r"[0-9a-f]{64}", text):
        raise IdentityError(
            f"{label} at {path} is not a 32-byte hex seed; "
            "refusing to replace it")
    return KeyMaterial(bytes.fromhex(text))


def _strict_json_loads(text, label):
    def no_duplicates(pairs):
        obj = {}
        for key, value in pairs:
            if key in obj:
                raise IdentityError(f"{label}: duplicate JSON key {key!r} "
                                    "(fail-closed)")
            obj[key] = value
        return obj
    try:
        return json.loads(text, object_pairs_hook=no_duplicates)
    except IdentityError:
        raise
    except Exception as exc:
        raise IdentityError(f"{label}: invalid JSON: {exc}")


def load_state(state_dir):
    p = _paths(state_dir)
    _assert_not_symlink(p["dir"], "cellkernel state directory")
    _assert_not_symlink(p["record"], "node record")
    if not p["record"].exists():
        raise IdentityError(
            f"node record missing at {p['record']}; refusing to "
            "remint a replacement identity (fail-closed)")
    record = _strict_json_loads(p["record"].read_text(encoding="utf-8"),
                                "node record")
    if not isinstance(record, dict):
        raise IdentityError("node record is corrupt: not an object")
    unknown = [k for k in record if k not in RECORD_FIELDS]
    if unknown:
        raise IdentityError(
            f"node record has unknown fields: {', '.join(unknown)} (fail-closed)")
    if (record.get("version") != 1 or record.get("kind") != RECORD_KIND
            or record.get("algorithm") != "Ed25519"
            or record.get("status") != "local-unapproved"
            or record.get("approval") != "not-approved"
            or record.get("note") != RECORD_NOTE):
        raise IdentityError(
            "node record claims an unsupported version/kind/status/approval; "
            "a local node identity is never approved")
    node = _load_key(p["node_key"], "node key")
    account_root = _load_key(p["account_key"], "account root key")
    if (record.get("identityId") != node.identity_id
            or record.get("publicKey") != node.public_key
            or record.get("accountId") != account_root.identity_id
            or record.get("accountPublicKey") != account_root.public_key):
        raise IdentityError(
            "node record does not match the keys on disk; "
            "refusing to trust this identity")
    return {"record": record, "node": node, "account_root": account_root}


# --- contract validation (mirror of the 33ID checkers, fail-closed) ----------

def _check_key_and_id(errors, label, identity_id, public_key):
    key_label = "accountPublicKey" if label == "accountId" else "publicKey"
    if not isinstance(identity_id, str) or not ID_RE.match(identity_id):
        errors.append(f"{label} must be 33id:ed25519:<43-char base64url>")
    elif not is_canonical_b64url(identity_id[len("33id:ed25519:"):], 32):
        errors.append(f"{label} must be canonical base64url (padding bits zero)")
    if not isinstance(public_key, str) or not KEY_RE.match(public_key):
        errors.append(f"{key_label} must be 43-char base64url (32 raw bytes)")
    elif not is_canonical_b64url(public_key, 32):
        errors.append(f"{key_label} must be canonical base64url (padding bits zero)")
    elif (isinstance(identity_id, str) and ID_RE.match(identity_id)
          and identity_id_for(public_key) != identity_id):
        errors.append(f"{label} is not the SHA-256 derivation of its public key")


def _check_signature_field(errors, label, signature):
    if signature is None:
        errors.append(f"{label} is missing (unsigned claims fail closed)")
        return False
    if not isinstance(signature, str) or not SIG_RE.match(signature):
        errors.append(f"{label} must be 86-char base64url (64 raw bytes)")
        return False
    if not is_canonical_b64url(signature, 64):
        errors.append(f"{label} must be canonical base64url (padding bits zero)")
        return False
    return True


def _check_window(errors, label, start, end, now_epoch, max_ttl=MAX_TTL_SEC):
    if not is_int(start) or not is_int(end):
        errors.append(f"{label} issuedAtEpoch/expiresAtEpoch must be integer epoch seconds")
        return False
    if not (MIN_EPOCH <= start <= MAX_EPOCH and MIN_EPOCH <= end <= MAX_EPOCH):
        errors.append(f"{label} issuedAtEpoch/expiresAtEpoch out of range ({MIN_EPOCH}..{MAX_EPOCH})")
        return False
    if end <= start:
        errors.append(f"{label} expiresAtEpoch must be after issuedAtEpoch")
    if end - start > max_ttl:
        errors.append(f"{label} TTL {end - start}s exceeds maximum {max_ttl}s")
    if now_epoch is not None and now_epoch >= end:
        errors.append(f"{label} has expired")
    if now_epoch is not None and now_epoch < start:
        errors.append(f"{label} is not yet valid (issuedAtEpoch in the future)")
    return True


def announcement_payload(r):
    return "\n".join([
        "33id-peer-announcement-v1", str(r.get("identityId")),
        str(r.get("project")), str(r.get("subjectKind")),
        str(r.get("status")), str(r.get("nonce")),
        ",".join(r.get("capabilities") or []),
        str(r.get("issuedAtEpoch")), str(r.get("expiresAtEpoch"))])


ANNOUNCEMENT_FIELDS = ["version", "kind", "algorithm", "identityId",
                       "publicKey", "project", "subjectKind", "status",
                       "capabilities", "nonce", "issuedAt", "expiresAt",
                       "issuedAtEpoch", "expiresAtEpoch", "signature", "note"]


def validate_announcement(r, now_epoch=None):
    if not isinstance(r, dict):
        return ["announcement must be an object"]
    errors = [f"unknown field: {k} (contract v1 is closed; extra claims fail closed)"
              for k in r if k not in ANNOUNCEMENT_FIELDS]
    if r.get("version") != 1:
        errors.append("version must be 1")
    if r.get("kind") != "33id-peer-identity-announcement":
        errors.append("kind must be 33id-peer-identity-announcement")
    if r.get("algorithm") != "Ed25519":
        errors.append("algorithm must be Ed25519")
    if r.get("status") != "local-unapproved":
        errors.append(f'status must be "local-unapproved" (got "{r.get("status")}"); '
                      "an announcement can never claim approval")
    _check_key_and_id(errors, "identityId", r.get("identityId"), r.get("publicKey"))
    if r.get("project") not in PROJECT_SUBJECTS:
        errors.append("project must be one of "
                      + ", ".join(PROJECT_SUBJECTS)
                      + " (four-project mission scope)")
    elif r.get("subjectKind") != PROJECT_SUBJECTS[r["project"]]:
        errors.append(f'subjectKind must be "{PROJECT_SUBJECTS[r["project"]]}" '
                      f'for project {r["project"]}')
    caps = r.get("capabilities")
    if (not isinstance(caps, list) or len(caps) > 32
            or any(not isinstance(c, str) or not CAPABILITY_RE.match(c) for c in caps)):
        errors.append("capabilities must be an array of at most 32 capability strings")
    elif len(set(caps)) != len(caps):
        errors.append("capabilities must be unique")
    if not isinstance(r.get("nonce"), str) or not KEY_RE.match(r["nonce"]):
        errors.append("nonce must be 43-char base64url (32 random bytes)")
    elif not is_canonical_b64url(r["nonce"], 32):
        errors.append("nonce must be canonical base64url (padding bits zero)")
    if _check_window(errors, "announcement", r.get("issuedAtEpoch"),
                     r.get("expiresAtEpoch"), now_epoch):
        if r.get("issuedAt") != iso_of(r["issuedAtEpoch"]):
            errors.append("issuedAt does not match issuedAtEpoch")
        if r.get("expiresAt") != iso_of(r["expiresAtEpoch"]):
            errors.append("expiresAt does not match expiresAtEpoch")
    if "note" in r and r["note"] != ANNOUNCEMENT_NOTE:
        errors.append("note must be the canonical local-unapproved disclaimer")
    if _check_signature_field(errors, "signature", r.get("signature")):
        if not verify_signature(announcement_payload(r), r["signature"],
                                r.get("publicKey")):
            errors.append("signature verification failed for canonical announcement payload")
    return errors


def _validate_approval_record(r, kind, status, start_key, max_ttl, now_epoch):
    fields = ["version", "kind", "algorithm", "identityId", "challenge",
              "scope", "expiresAt", "expiresAtEpoch", "publicKey",
              "signature", "status", "note", start_key, start_key + "Epoch"]
    if kind == "aweos-device-approval-request":
        fields.append("audience")
    if not isinstance(r, dict):
        return ["record must be an object"]
    errors = [f"unknown field: {k} (contract v1 is closed)"
              for k in r if k not in fields]
    if r.get("version") != 1:
        errors.append("version must be 1")
    if r.get("kind") != kind:
        errors.append(f"kind must be {kind}")
    if r.get("algorithm") != "Ed25519":
        errors.append("algorithm must be Ed25519")
    if r.get("status") != status:
        errors.append(f'status must be "{status}" (got "{r.get("status")}")')
    _check_key_and_id(errors, "identityId", r.get("identityId"), r.get("publicKey"))
    if not isinstance(r.get("scope"), str) or not SCOPE_RE.match(r["scope"]):
        errors.append("scope invalid (1-64 chars: letters, digits, . _ : / -)")
    challenge = r.get("challenge")
    if not isinstance(challenge, str) or len(challenge) < 40:
        errors.append("challenge must be at least 40 chars of base64url entropy")
    elif not is_canonical_b64url(challenge):
        errors.append("challenge must be canonical base64url")
    start, end = r.get(start_key + "Epoch"), r.get("expiresAtEpoch")
    if _check_window(errors, kind, start, end, now_epoch, max_ttl):
        if r.get(start_key) != iso_of(start):
            errors.append(f"{start_key} does not match {start_key}Epoch")
        if r.get("expiresAt") != iso_of(end):
            errors.append("expiresAt does not match expiresAtEpoch")
    if kind == "aweos-device-approval-request" and r.get("audience") != AUDIENCE:
        errors.append(f"audience must be {AUDIENCE}")
    if _check_signature_field(errors, "signature", r.get("signature")):
        if kind == "aweos-device-approval-request":
            payload = "\n".join(["33id-proof-v1", str(r.get("identityId")),
                                 str(challenge), AUDIENCE,
                                 str(start), str(end)])
        else:
            payload = "\n".join(["33id-local-grant-v1", str(r.get("identityId")),
                                 str(challenge), str(r.get("scope")),
                                 str(start), str(end)])
        if not verify_signature(payload, r["signature"], r.get("publicKey")):
            errors.append("signature verification failed for canonical payload")
    return errors


def account_link_payload(manifest, enrollment):
    return "\n".join(["33id-account-link-v1", str(manifest.get("accountId")),
                      str(enrollment.get("project")),
                      str(enrollment.get("identityId")),
                      str(manifest.get("nonce")),
                      str(manifest.get("issuedAtEpoch")),
                      str(manifest.get("expiresAtEpoch"))])


def account_aggregation_payload(m):
    lines = ["33id-account-aggregation-v1", str(m.get("accountId")),
             str(m.get("status")), str(m.get("nonce")),
             str(m.get("issuedAtEpoch")), str(m.get("expiresAtEpoch"))]
    for e in m.get("enrollments") or []:
        a = e.get("announcement") or {}
        d = e.get("deviceApproval") or {}
        req = d.get("request") or {}
        grant = d.get("grant") or {}
        lines.append("|".join([
            str(e.get("project")), str(e.get("subjectKind")),
            str(e.get("identityId")), str(e.get("publicKey")),
            str(a.get("nonce")), ",".join(a.get("capabilities") or []),
            str(a.get("expiresAtEpoch")),
            (f"{req.get('challenge')}:{req.get('scope')}:{req.get('expiresAtEpoch')}"
             if d.get("request") else "-"),
            (f"{grant.get('challenge')}:{grant.get('scope')}:{grant.get('expiresAtEpoch')}"
             if d.get("grant") else "-"),
            str(e.get("linkSignature"))]))
    return "\n".join(lines)


ENROLLMENT_FIELDS = ["project", "subjectKind", "identityId", "publicKey",
                     "announcement", "linkSignature", "deviceApproval"]


def _validate_enrollment(errors, at, e, manifest, now_epoch, seen_nonces):
    if not isinstance(e, dict):
        errors.append(f"{at} must be an object")
        return
    for k in e:
        if k not in ENROLLMENT_FIELDS:
            errors.append(f"{at}: unknown field: {k} (contract v1 is closed)")
    for f in ENROLLMENT_FIELDS:
        if f not in ("deviceApproval", "linkSignature") and f not in e:
            errors.append(f"{at}: missing field: {f}")
    if e.get("project") not in PROJECT_SUBJECTS:
        errors.append(f'{at}: unknown project "{e.get("project")}"')
    elif e.get("subjectKind") != PROJECT_SUBJECTS[e["project"]]:
        errors.append(f'{at}: subjectKind must be '
                      f'"{PROJECT_SUBJECTS[e["project"]]}" for {e["project"]}')
    _check_key_and_id(errors, f"{at} identityId", e.get("identityId"),
                      e.get("publicKey"))
    start, end = manifest.get("issuedAtEpoch"), manifest.get("expiresAtEpoch")
    window_ok = is_int(start) and is_int(end)
    announcement = e.get("announcement")
    if not isinstance(announcement, dict):
        errors.append(f"{at}: announcement must embed the full signed announcement object")
    else:
        errors += [f"{at}.announcement: {err}"
                   for err in validate_announcement(announcement, now_epoch)]
        for f in ("project", "subjectKind", "identityId", "publicKey"):
            if announcement.get(f) != e.get(f):
                errors.append(f"{at}: announcement {f} does not match enrollment {f}")
        if announcement.get("nonce") in seen_nonces:
            errors.append(f"{at}: announcement nonce reuse")
        seen_nonces.add(announcement.get("nonce"))
        if window_ok and is_int(announcement.get("issuedAtEpoch")) \
                and announcement["issuedAtEpoch"] > start:
            errors.append(f"{at}: announcement issued after the manifest")
        if window_ok and is_int(announcement.get("expiresAtEpoch")) \
                and end > announcement["expiresAtEpoch"]:
            errors.append(f"{at}: manifest outlives the announcement")
    if "deviceApproval" in e:
        d = e["deviceApproval"]
        if e.get("project") != "AWEOS":
            errors.append(f"{at}: deviceApproval is only valid on an AWEOS device enrollment")
        if not isinstance(d, dict) or not isinstance(d.get("request"), dict):
            errors.append(f"{at}: deviceApproval.request must embed the full signed request object")
        else:
            for k in d:
                if k not in ("request", "grant"):
                    errors.append(f"{at}.deviceApproval: unknown field: {k}")
            errors += [f"{at}.deviceApproval.request: {err}" for err in
                       _validate_approval_record(
                           d["request"], "aweos-device-approval-request",
                           "pending-local", "issuedAt", 1440 * 60, now_epoch)]
            for f in ("identityId", "publicKey"):
                if d["request"].get(f) != e.get(f):
                    errors.append(f"{at}: deviceApproval request {f} does not match enrollment {f}")
            if window_ok and is_int(d["request"].get("expiresAtEpoch")) \
                    and end > d["request"]["expiresAtEpoch"]:
                errors.append(f"{at}: manifest outlives the device-approval request")
            if "grant" in d:
                if not isinstance(d["grant"], dict):
                    errors.append(f"{at}: deviceApproval.grant must embed the full signed grant object")
                else:
                    errors += [f"{at}.deviceApproval.grant: {err}" for err in
                               _validate_approval_record(
                                   d["grant"], "aweos-device-approval-grant",
                                   "approved-local-only", "grantedAt",
                                   10080 * 60, now_epoch)]
                    for f in ("identityId", "challenge", "scope", "publicKey"):
                        if d["grant"].get(f) != d["request"].get(f):
                            errors.append(f"{at}.deviceApproval pair: grant {f} does not match request {f}")
                    if window_ok and is_int(d["grant"].get("expiresAtEpoch")) \
                            and end > d["grant"]["expiresAtEpoch"]:
                        errors.append(f"{at}: manifest outlives the device-approval grant")
    if _check_signature_field(errors, f"{at} linkSignature",
                              e.get("linkSignature")) and window_ok:
        if not verify_signature(account_link_payload(manifest, e),
                                e["linkSignature"], e.get("publicKey")):
            errors.append(f"{at}: linkSignature verification failed "
                          "(enrollment key did not consent to link under this account)")


MANIFEST_FIELDS = ["version", "kind", "algorithm", "accountId",
                   "accountPublicKey", "status", "enrollments", "nonce",
                   "issuedAt", "expiresAt", "issuedAtEpoch",
                   "expiresAtEpoch", "signature", "note"]


def validate_account_aggregation(m, now_epoch=None):
    if not isinstance(m, dict):
        return ["account aggregation manifest must be an object"]
    errors = [f"unknown field: {k} (contract v1 is closed)"
              for k in m if k not in MANIFEST_FIELDS]
    for f in MANIFEST_FIELDS:
        if f not in ("note", "signature") and f not in m:
            errors.append(f"missing field: {f}")
    if m.get("version") != 1:
        errors.append("version must be 1")
    if m.get("kind") != "33id-account-aggregation":
        errors.append("kind must be 33id-account-aggregation")
    if m.get("algorithm") != "Ed25519":
        errors.append("algorithm must be Ed25519")
    if m.get("status") != "linked-local-only":
        errors.append(f'status must be "linked-local-only" (got "{m.get("status")}"); '
                      "aggregation can never claim approval or authentication")
    _check_key_and_id(errors, "accountId", m.get("accountId"),
                      m.get("accountPublicKey"))
    if not isinstance(m.get("nonce"), str) or not KEY_RE.match(m["nonce"]):
        errors.append("nonce must be 43-char base64url (32 random bytes)")
    elif not is_canonical_b64url(m["nonce"], 32):
        errors.append("nonce must be canonical base64url (padding bits zero)")
    if _check_window(errors, "manifest", m.get("issuedAtEpoch"),
                     m.get("expiresAtEpoch"), now_epoch):
        if m.get("issuedAt") != iso_of(m["issuedAtEpoch"]):
            errors.append("issuedAt does not match issuedAtEpoch")
        if m.get("expiresAt") != iso_of(m["expiresAtEpoch"]):
            errors.append("expiresAt does not match expiresAtEpoch")
    if "note" in m and m["note"] != ACCOUNT_NOTE:
        errors.append("note must be the canonical linked-local-only disclaimer")
    enrollments = m.get("enrollments")
    if not isinstance(enrollments, list) or not (1 <= len(enrollments) <= len(PROJECT_ORDER)):
        errors.append(f"enrollments must be an array of 1..{len(PROJECT_ORDER)} project enrollments")
    else:
        seen_projects, seen_nonces, last_order = set(), {m.get("nonce")}, -1
        for i, e in enumerate(enrollments):
            if isinstance(e, dict) and e.get("project") in PROJECT_SUBJECTS:
                if e["project"] in seen_projects:
                    errors.append(f"enrollments[{i}]: duplicate enrollment for project {e['project']}")
                seen_projects.add(e["project"])
                order = PROJECT_ORDER.index(e["project"])
                if order <= last_order:
                    errors.append(f"enrollments[{i}]: enrollments must be in canonical project order")
                last_order = max(last_order, order)
            _validate_enrollment(errors, f"enrollments[{i}]", e, m,
                                 now_epoch, seen_nonces)
    if _check_signature_field(errors, "signature", m.get("signature")):
        if not verify_signature(account_aggregation_payload(m),
                                m["signature"], m.get("accountPublicKey")):
            errors.append("signature verification failed for canonical account aggregation payload")
    return errors


def summarize(m):
    enrolled = [e["project"] for e in m.get("enrollments") or []]
    return {
        "accountId": m.get("accountId"),
        "status": "linked-local-only",
        "enrolledProjects": enrolled,
        "missingProjects": [p for p in PROJECT_ORDER if p not in enrolled],
        "approved": 0,
        "authenticated": False,
    }


# --- enrollment exchange ----------------------------------------------------

INVITE_FIELDS = ["version", "kind", "algorithm", "accountId",
                 "accountPublicKey", "project", "subjectKind", "status",
                 "nonce", "issuedAt", "expiresAt", "issuedAtEpoch",
                 "expiresAtEpoch", "signature", "note"]
BUNDLE_FIELDS = ["version", "kind", "algorithm", "accountId", "project",
                 "subjectKind", "status", "inviteNonce", "issuedAtEpoch",
                 "expiresAtEpoch", "enrollment", "note"]


def enrollment_invite_payload(invite):
    return "\n".join(["33id-enrollment-invite-v1", str(invite.get("accountId")),
                      str(invite.get("project")),
                      str(invite.get("subjectKind")),
                      str(invite.get("nonce")),
                      str(invite.get("issuedAtEpoch")),
                      str(invite.get("expiresAtEpoch"))])


def validate_invite(invite, now_epoch=None):
    if not isinstance(invite, dict):
        return ["enrollment invite must be an object"]
    errors = [f"unknown field: {k} (exchange v1 is closed)"
              for k in invite if k not in INVITE_FIELDS]
    for f in INVITE_FIELDS:
        if f not in ("note", "signature") and f not in invite:
            errors.append(f"missing field: {f}")
    if invite.get("version") != 1:
        errors.append("version must be 1")
    if invite.get("kind") != "33id-account-enrollment-invite":
        errors.append("kind must be 33id-account-enrollment-invite")
    if invite.get("algorithm") != "Ed25519":
        errors.append("algorithm must be Ed25519")
    if invite.get("status") != "linked-local-only":
        errors.append(f'status must be "linked-local-only" (got "{invite.get("status")}")')
    _check_key_and_id(errors, "accountId", invite.get("accountId"),
                      invite.get("accountPublicKey"))
    if invite.get("project") not in PROJECT_SUBJECTS:
        errors.append(f'unknown project "{invite.get("project")}"')
    elif invite.get("subjectKind") != PROJECT_SUBJECTS[invite["project"]]:
        errors.append(f'subjectKind must be "{PROJECT_SUBJECTS[invite["project"]]}" '
                      f'for project {invite["project"]}')
    if not isinstance(invite.get("nonce"), str) or not KEY_RE.match(invite["nonce"]):
        errors.append("nonce must be 43-char base64url (32 random bytes)")
    elif not is_canonical_b64url(invite["nonce"], 32):
        errors.append("nonce must be canonical base64url (padding bits zero)")
    if _check_window(errors, "invite", invite.get("issuedAtEpoch"),
                     invite.get("expiresAtEpoch"), now_epoch):
        if invite.get("issuedAt") != iso_of(invite["issuedAtEpoch"]):
            errors.append("issuedAt does not match issuedAtEpoch")
        if invite.get("expiresAt") != iso_of(invite["expiresAtEpoch"]):
            errors.append("expiresAt does not match expiresAtEpoch")
    if "note" in invite and invite["note"] != INVITE_NOTE:
        errors.append("note must be the canonical linked-local-only invite disclaimer")
    if _check_signature_field(errors, "signature", invite.get("signature")):
        if not verify_signature(enrollment_invite_payload(invite),
                                invite["signature"],
                                invite.get("accountPublicKey")):
            errors.append("signature verification failed for canonical enrollment invite payload")
    return errors


def validate_bundle(bundle, invite, now_epoch=None):
    if not isinstance(bundle, dict):
        return ["enrollment bundle must be an object"]
    errors = [f"invite: {err}" for err in validate_invite(invite, now_epoch)]
    errors += [f"unknown field: {k} (exchange v1 is closed)"
               for k in bundle if k not in BUNDLE_FIELDS]
    for f in BUNDLE_FIELDS:
        if f != "note" and f not in bundle:
            errors.append(f"missing field: {f}")
    if bundle.get("version") != 1:
        errors.append("version must be 1")
    if bundle.get("kind") != "33id-account-enrollment-bundle":
        errors.append("kind must be 33id-account-enrollment-bundle")
    if bundle.get("algorithm") != "Ed25519":
        errors.append("algorithm must be Ed25519")
    if bundle.get("status") != "linked-local-only":
        errors.append(f'status must be "linked-local-only" (got "{bundle.get("status")}")')
    for field, expected in [("accountId", (invite or {}).get("accountId")),
                            ("project", (invite or {}).get("project")),
                            ("subjectKind", (invite or {}).get("subjectKind")),
                            ("inviteNonce", (invite or {}).get("nonce")),
                            ("issuedAtEpoch", (invite or {}).get("issuedAtEpoch")),
                            ("expiresAtEpoch", (invite or {}).get("expiresAtEpoch"))]:
        if bundle.get(field) != expected:
            errors.append(f"bundle {field} does not match the invite")
    _check_window(errors, "bundle", bundle.get("issuedAtEpoch"),
                  bundle.get("expiresAtEpoch"), now_epoch)
    if "note" in bundle and bundle["note"] != BUNDLE_NOTE:
        errors.append("note must be the canonical linked-local-only bundle disclaimer")
    enrollment = bundle.get("enrollment")
    if not isinstance(enrollment, dict):
        errors.append("enrollment must embed the full enrollment object")
        return errors
    if enrollment.get("project") != bundle.get("project"):
        errors.append("enrollment project does not match bundle project")
    consent_manifest = {"accountId": bundle.get("accountId"),
                        "nonce": bundle.get("inviteNonce"),
                        "issuedAtEpoch": bundle.get("issuedAtEpoch"),
                        "expiresAtEpoch": bundle.get("expiresAtEpoch")}
    _validate_enrollment(errors, "enrollment", enrollment, consent_manifest,
                         now_epoch, {bundle.get("inviteNonce")})
    return errors


def _consent_enrollment(invite, announcement, sign, device_approval=None):
    enrollment = {
        "project": announcement["project"],
        "subjectKind": announcement["subjectKind"],
        "identityId": announcement["identityId"],
        "publicKey": announcement["publicKey"],
        "announcement": announcement,
    }
    if device_approval is not None:
        enrollment["deviceApproval"] = device_approval
    enrollment["linkSignature"] = sign(account_link_payload(
        {"accountId": invite["accountId"], "nonce": invite["nonce"],
         "issuedAtEpoch": invite["issuedAtEpoch"],
         "expiresAtEpoch": invite["expiresAtEpoch"]}, enrollment))
    return enrollment


def _nonce():
    return b64url(secrets.token_bytes(32))


def _check_ttl(ttl_sec):
    if not is_int(ttl_sec) or ttl_sec <= 0 or ttl_sec > MAX_TTL_SEC:
        raise IdentityError(f"ttl-sec must be 1..={MAX_TTL_SEC}")


# --- producer operations ----------------------------------------------------

def build_announcement(state, now_epoch, ttl_sec=3600):
    _check_ttl(ttl_sec)
    node = state["node"]
    announcement = {
        "version": 1, "kind": "33id-peer-identity-announcement",
        "algorithm": "Ed25519",
        "identityId": node.identity_id, "publicKey": node.public_key,
        "project": PROJECT, "subjectKind": SUBJECT,
        "status": "local-unapproved", "capabilities": ["cellkernel-node"],
        "nonce": _nonce(), "issuedAt": iso_of(now_epoch),
        "expiresAt": iso_of(now_epoch + ttl_sec),
        "issuedAtEpoch": now_epoch, "expiresAtEpoch": now_epoch + ttl_sec,
    }
    announcement["signature"] = node.sign(announcement_payload(announcement))
    announcement["note"] = ANNOUNCEMENT_NOTE
    errors = validate_announcement(announcement, now_epoch)
    if errors:
        raise IdentityError("refusing to emit invalid announcement:\n- "
                            + "\n- ".join(errors))
    return announcement


def build_account_manifest(state, now_epoch, ttl_sec=3600):
    announcement = build_announcement(state, now_epoch, ttl_sec)
    node, root = state["node"], state["account_root"]
    enrollment = {
        "project": PROJECT, "subjectKind": SUBJECT,
        "identityId": node.identity_id, "publicKey": node.public_key,
        "announcement": announcement,
    }
    manifest = {
        "version": 1, "kind": "33id-account-aggregation",
        "algorithm": "Ed25519",
        "accountId": root.identity_id, "accountPublicKey": root.public_key,
        "status": "linked-local-only", "enrollments": [enrollment],
        "nonce": _nonce(), "issuedAt": iso_of(now_epoch),
        "expiresAt": iso_of(now_epoch + ttl_sec),
        "issuedAtEpoch": now_epoch, "expiresAtEpoch": now_epoch + ttl_sec,
    }
    while manifest["nonce"] == announcement["nonce"]:
        manifest["nonce"] = _nonce()
    enrollment["linkSignature"] = node.sign(
        account_link_payload(manifest, enrollment))
    manifest["signature"] = root.sign(account_aggregation_payload(manifest))
    manifest["note"] = ACCOUNT_NOTE
    errors = validate_account_aggregation(manifest, now_epoch)
    if errors:
        raise IdentityError(
            "refusing to emit manifest that fails the aggregation rules:\n- "
            + "\n- ".join(errors))
    return manifest


def create_invite(state, project, now_epoch, ttl_sec=1800):
    if project not in PROJECT_SUBJECTS:
        raise IdentityError(
            f'unknown project "{project}" (must be one of '
            + ", ".join(PROJECT_SUBJECTS) + "; four-project mission scope)")
    if project == PROJECT:
        raise IdentityError(
            "refusing to invite AWE_OS_Cellkernel from AWE_OS_Cellkernel "
            "(the holder enrollment already enrolls the node identity)")
    _check_ttl(ttl_sec)
    root = state["account_root"]
    invite = {
        "version": 1, "kind": "33id-account-enrollment-invite",
        "algorithm": "Ed25519",
        "accountId": root.identity_id, "accountPublicKey": root.public_key,
        "project": project, "subjectKind": PROJECT_SUBJECTS[project],
        "status": "linked-local-only", "nonce": _nonce(),
        "issuedAt": iso_of(now_epoch),
        "expiresAt": iso_of(now_epoch + ttl_sec),
        "issuedAtEpoch": now_epoch, "expiresAtEpoch": now_epoch + ttl_sec,
    }
    invite["signature"] = root.sign(enrollment_invite_payload(invite))
    invite["note"] = INVITE_NOTE
    errors = validate_invite(invite, now_epoch)
    if errors:
        raise IdentityError("refusing to emit invalid invite:\n- "
                            + "\n- ".join(errors))
    announcement = build_announcement(
        state, now_epoch, min(ttl_sec + 1800, MAX_TTL_SEC))
    while announcement["nonce"] == invite["nonce"]:
        announcement = build_announcement(
            state, now_epoch, min(ttl_sec + 1800, MAX_TTL_SEC))
    holder_enrollment = _consent_enrollment(invite, announcement,
                                            state["node"].sign)
    return {
        "invite": invite, "holderEnrollment": holder_enrollment,
        "status": "linked-local-only", "approval": "not-approved",
        "note": "Extract the bare invite object for the invited program; "
                "keep holderEnrollment for countersigning. "
                "linked-local-only: not approval, not authentication.",
    }


def create_bundle(state, invite, announcement, now_epoch):
    if not isinstance(invite, dict) or invite.get("project") != PROJECT:
        raise IdentityError(
            f"invite is for project {(invite or {}).get('project')}, not "
            f"{PROJECT}; refusing to consent for another program")
    node = state["node"]
    if (not isinstance(announcement, dict)
            or announcement.get("identityId") != node.identity_id
            or announcement.get("publicKey") != node.public_key):
        raise IdentityError(
            "announcement is not this node identity; "
            "refusing to consent for another identity")
    invite_errors = validate_invite(invite, now_epoch)
    if invite_errors:
        raise IdentityError("refusing to consent to invalid invite:\n- "
                            + "\n- ".join(invite_errors))
    bundle = {
        "version": 1, "kind": "33id-account-enrollment-bundle",
        "algorithm": "Ed25519",
        "accountId": invite["accountId"], "project": invite["project"],
        "subjectKind": invite["subjectKind"],
        "status": "linked-local-only", "inviteNonce": invite["nonce"],
        "issuedAtEpoch": invite["issuedAtEpoch"],
        "expiresAtEpoch": invite["expiresAtEpoch"],
        "enrollment": _consent_enrollment(invite, announcement, node.sign),
        "note": BUNDLE_NOTE,
    }
    errors = validate_bundle(bundle, invite, now_epoch)
    if errors:
        raise IdentityError("refusing to emit invalid bundle:\n- "
                            + "\n- ".join(errors))
    return bundle


def assemble_manifest(state, invite, bundle, holder_enrollments, now_epoch):
    root = state["account_root"]
    if (not isinstance(invite, dict)
            or invite.get("accountId") != root.identity_id
            or invite.get("accountPublicKey") != root.public_key):
        raise IdentityError(
            "invite was not issued by this local account root; "
            "refusing to countersign another account's enrollment")
    bundle_errors = validate_bundle(bundle, invite, now_epoch)
    if bundle_errors:
        raise IdentityError("refusing to assemble from invalid bundle:\n- "
                            + "\n- ".join(bundle_errors))
    if not isinstance(holder_enrollments, list):
        raise IdentityError("holder-enrollments must be a JSON array")
    enrollments = list(holder_enrollments) + [bundle["enrollment"]]
    projects = [e.get("project") if isinstance(e, dict) else None
                for e in enrollments]
    if len(set(projects)) != len(projects):
        raise IdentityError(
            f"duplicate enrollment project in assembly ({', '.join(map(str, projects))}); "
            "one enrollment per project")
    enrollments.sort(key=lambda e: PROJECT_ORDER.index(e["project"])
                     if e.get("project") in PROJECT_ORDER else len(PROJECT_ORDER))
    manifest = {
        "version": 1, "kind": "33id-account-aggregation",
        "algorithm": "Ed25519",
        "accountId": invite["accountId"],
        "accountPublicKey": invite["accountPublicKey"],
        "status": "linked-local-only", "enrollments": enrollments,
        "nonce": invite["nonce"], "issuedAt": invite["issuedAt"],
        "expiresAt": invite["expiresAt"],
        "issuedAtEpoch": invite["issuedAtEpoch"],
        "expiresAtEpoch": invite["expiresAtEpoch"],
    }
    manifest["signature"] = root.sign(account_aggregation_payload(manifest))
    manifest["note"] = ACCOUNT_NOTE
    errors = validate_account_aggregation(manifest, now_epoch)
    if errors:
        raise IdentityError(
            "refusing to emit assembled manifest that fails the "
            "aggregation rules:\n- " + "\n- ".join(errors))
    return manifest


def _load_strict(path):
    return _strict_json_loads(Path(path).read_text(encoding="utf-8"), path)


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Cellkernel 33ID enrollment producer (host-side, "
                    "linked-local-only, approved 0)")
    parser.add_argument("command", choices=[
        "init", "show", "announce", "account-manifest", "invite",
        "bundle", "assemble"])
    parser.add_argument("--state-dir", required=True,
                        help="operator-chosen state directory (keys are "
                             "never stored in the repository by default)")
    parser.add_argument("--project")
    parser.add_argument("--invite")
    parser.add_argument("--announcement")
    parser.add_argument("--bundle")
    parser.add_argument("--holder-enrollments")
    parser.add_argument("--ttl-sec", type=int)
    parser.add_argument("--now-epoch", type=int)
    args = parser.parse_args(argv)
    now_epoch = args.now_epoch if args.now_epoch is not None else int(time.time())
    try:
        if args.command == "init":
            state = init_state(args.state_dir, now_epoch)
            print(json.dumps(state["record"], indent=2))
            print("Cellkernel node identity created (local-unapproved, "
                  "not-approved; keys 0600, never share them). Enrollment "
                  "proves key possession only.", file=sys.stderr)
            return 0
        state = load_state(args.state_dir)
        ttl = args.ttl_sec
        if args.command == "show":
            out = state["record"]
        elif args.command == "announce":
            out = build_announcement(state, now_epoch,
                                     ttl if ttl is not None else 3600)
        elif args.command == "account-manifest":
            out = build_account_manifest(state, now_epoch,
                                         ttl if ttl is not None else 3600)
            print("Manifest summary: " + json.dumps(summarize(out)),
                  file=sys.stderr)
        elif args.command == "invite":
            if not args.project:
                raise IdentityError("invite requires --project PROJECT")
            out = create_invite(state, args.project, now_epoch,
                                ttl if ttl is not None else 1800)
        elif args.command == "bundle":
            if not args.invite or not args.announcement:
                raise IdentityError(
                    "bundle requires --invite FILE and --announcement FILE")
            out = create_bundle(state, _load_strict(args.invite),
                                _load_strict(args.announcement), now_epoch)
        elif args.command == "assemble":
            if not args.invite or not args.bundle or not args.holder_enrollments:
                raise IdentityError(
                    "assemble requires --invite, --bundle and "
                    "--holder-enrollments files")
            out = assemble_manifest(
                state, _load_strict(args.invite), _load_strict(args.bundle),
                _load_strict(args.holder_enrollments), now_epoch)
            print("Assembled manifest summary: " + json.dumps(summarize(out)),
                  file=sys.stderr)
        print(json.dumps(out, indent=2))
        return 0
    except IdentityError as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
