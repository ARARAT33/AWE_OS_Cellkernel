import importlib.util
import json
import os
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location(
    "cellkernel_identity", ROOT / "scripts" / "cellkernel-identity.py"
)
CK = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(CK)

NOW = 1_800_000_000


def other_key_announcement(project, issued, expires):
    key = CK.KeyMaterial(bytes(range(32)))
    announcement = {
        "version": 1, "kind": "33id-peer-identity-announcement",
        "algorithm": "Ed25519",
        "identityId": key.identity_id, "publicKey": key.public_key,
        "project": project, "subjectKind": CK.PROJECT_SUBJECTS[project],
        "status": "local-unapproved", "capabilities": [],
        "nonce": CK.b64url(b"\x07" * 32),
        "issuedAt": CK.iso_of(issued), "expiresAt": CK.iso_of(expires),
        "issuedAtEpoch": issued, "expiresAtEpoch": expires,
    }
    announcement["signature"] = key.sign(CK.announcement_payload(announcement))
    announcement["note"] = CK.ANNOUNCEMENT_NOTE
    return key, announcement


class VerifyTests(unittest.TestCase):
    def test_rfc8032_vector_verifies_and_tamper_fails(self):
        public_key = bytes.fromhex(
            "d75a980182b10ab7d54bfed3c964073a"
            "0ee172f3daa62325af021a68f707511a")
        signature = bytes.fromhex(
            "e5564300c360ac729086e2cc806e828a"
            "84877f1eb8e5d974d873e06522490155"
            "5fb8821590a33bacc61e39701cf9b46b"
            "d25bf5f0595bbe24655141438e7a100b")
        self.assertTrue(CK.ed25519_verify(public_key, b"", signature))
        self.assertFalse(CK.ed25519_verify(public_key, b"x", signature))
        forged = bytearray(signature)
        forged[40] ^= 1
        self.assertFalse(CK.ed25519_verify(public_key, b"", bytes(forged)))


class ProducerTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name) / "state"

    def tearDown(self):
        self.tmp.cleanup()

    def test_init_announce_manifest_honest(self):
        state = CK.init_state(self.dir, NOW)
        self.assertEqual(state["record"]["status"], "local-unapproved")
        self.assertEqual(state["record"]["approval"], "not-approved")
        self.assertNotEqual(state["record"]["identityId"],
                            state["record"]["accountId"])
        if os.name != "nt":
            for name in ("node.key.hex", "account-root.key.hex"):
                mode = stat.S_IMODE((self.dir / name).stat().st_mode)
                self.assertEqual(mode, 0o600, name)
        announcement = CK.build_announcement(state, NOW)
        self.assertEqual(CK.validate_announcement(announcement, NOW), [])
        self.assertEqual(announcement["project"], "AWE_OS_Cellkernel")
        self.assertEqual(announcement["subjectKind"], "cellkernel-node")
        manifest = CK.build_account_manifest(state, NOW)
        self.assertEqual(CK.validate_account_aggregation(manifest, NOW), [])
        summary = CK.summarize(manifest)
        self.assertEqual(summary["enrolledProjects"], ["AWE_OS_Cellkernel"])
        self.assertEqual(summary["missingProjects"],
                         ["AWENET", "AWEOS", "33ID-"])
        self.assertEqual(summary["status"], "linked-local-only")
        self.assertEqual(summary["approved"], 0)
        self.assertFalse(summary["authenticated"])
        # Reloading yields the same identities (no silent remint).
        again = CK.load_state(self.dir)
        self.assertEqual(again["node"].identity_id,
                         state["node"].identity_id)
        self.assertEqual(again["account_root"].identity_id,
                         state["account_root"].identity_id)

    def test_fail_closed_state(self):
        CK.init_state(self.dir, NOW)
        with self.assertRaisesRegex(CK.IdentityError, "refusing to overwrite"):
            CK.init_state(self.dir, NOW)
        record_path = self.dir / "cellkernel-identity.json"
        record = json.loads(record_path.read_text())
        record_path.write_text(json.dumps({**record, "approval": "approved"}))
        with self.assertRaisesRegex(CK.IdentityError, "never approved"):
            CK.load_state(self.dir)
        record_path.write_text(json.dumps(record))
        if os.name != "nt":
            os.chmod(self.dir / "node.key.hex", 0o644)
            with self.assertRaisesRegex(CK.IdentityError, "expected 600"):
                CK.load_state(self.dir)
            os.chmod(self.dir / "node.key.hex", 0o600)
        (self.dir / "account-root.key.hex").unlink()
        with self.assertRaisesRegex(CK.IdentityError, "refusing to remint"):
            CK.load_state(self.dir)

    def test_holder_invite_bundle_assemble(self):
        state = CK.init_state(self.dir, NOW)
        created = CK.create_invite(state, "AWENET", NOW)
        invite = created["invite"]
        self.assertEqual(CK.validate_invite(invite, NOW), [])
        self.assertEqual(created["holderEnrollment"]["project"],
                         "AWE_OS_Cellkernel")
        # The invited AWENET peer bundles with its covering announcement.
        peer, announcement = other_key_announcement("AWENET", NOW - 60,
                                                    NOW + 3600)
        bundle = {
            "version": 1, "kind": "33id-account-enrollment-bundle",
            "algorithm": "Ed25519", "accountId": invite["accountId"],
            "project": "AWENET", "subjectKind": "awenet-peer",
            "status": "linked-local-only", "inviteNonce": invite["nonce"],
            "issuedAtEpoch": invite["issuedAtEpoch"],
            "expiresAtEpoch": invite["expiresAtEpoch"],
            "enrollment": CK._consent_enrollment(invite, announcement,
                                                 peer.sign),
            "note": CK.BUNDLE_NOTE,
        }
        self.assertEqual(CK.validate_bundle(bundle, invite, NOW + 1), [])
        manifest = CK.assemble_manifest(
            state, invite, bundle, [created["holderEnrollment"]], NOW + 2)
        self.assertEqual(CK.validate_account_aggregation(manifest, NOW + 2),
                         [])
        summary = CK.summarize(manifest)
        self.assertEqual(summary["enrolledProjects"],
                         ["AWENET", "AWE_OS_Cellkernel"])
        self.assertEqual(summary["missingProjects"], ["AWEOS", "33ID-"])
        self.assertEqual(summary["approved"], 0)
        # Inviting itself or an out-of-scope project is refused.
        with self.assertRaisesRegex(CK.IdentityError, "refusing to invite"):
            CK.create_invite(state, "AWE_OS_Cellkernel", NOW)
        with self.assertRaisesRegex(CK.IdentityError, "unknown project"):
            CK.create_invite(state, "AWESearch", NOW)

    def test_invited_side_bundle_only_own_invite(self):
        state = CK.init_state(self.dir, NOW)
        announcement = CK.build_announcement(state, NOW - 60, 7200)
        root = CK.KeyMaterial(b"\x09" * 32)
        invite = {
            "version": 1, "kind": "33id-account-enrollment-invite",
            "algorithm": "Ed25519",
            "accountId": root.identity_id,
            "accountPublicKey": root.public_key,
            "project": "AWE_OS_Cellkernel", "subjectKind": "cellkernel-node",
            "status": "linked-local-only", "nonce": CK.b64url(b"\x03" * 32),
            "issuedAt": CK.iso_of(NOW), "expiresAt": CK.iso_of(NOW + 1800),
            "issuedAtEpoch": NOW, "expiresAtEpoch": NOW + 1800,
        }
        invite["signature"] = root.sign(CK.enrollment_invite_payload(invite))
        invite["note"] = CK.INVITE_NOTE
        bundle = CK.create_bundle(state, invite, announcement, NOW + 1)
        self.assertEqual(CK.validate_bundle(bundle, invite, NOW + 1), [])
        self.assertEqual(bundle["enrollment"]["identityId"],
                         state["node"].identity_id)
        # Forged invite signature gets no consent.
        forged = {**invite, "signature": root.sign("forged")}
        with self.assertRaisesRegex(CK.IdentityError,
                                    "refusing to consent to invalid invite"):
            CK.create_bundle(state, forged, announcement, NOW + 1)
        # Wrong-project invite and another identity's announcement refuse.
        wrong = {**invite, "project": "AWENET",
                 "subjectKind": "awenet-peer"}
        wrong["signature"] = root.sign(CK.enrollment_invite_payload(wrong))
        with self.assertRaisesRegex(CK.IdentityError,
                                    "refusing to consent for another program"):
            CK.create_bundle(state, wrong, announcement, NOW + 1)
        _, stranger_ann = other_key_announcement("AWE_OS_Cellkernel",
                                                 NOW - 60, NOW + 3600)
        with self.assertRaisesRegex(CK.IdentityError,
                                    "not this node identity"):
            CK.create_bundle(state, invite, stranger_ann, NOW + 1)

    def test_cli_round_trip(self):
        tool = str(ROOT / "scripts" / "cellkernel-identity.py")
        env = {**os.environ}
        init = subprocess.run(
            [sys.executable, tool, "init", "--state-dir", str(self.dir)],
            capture_output=True, text=True, env=env)
        self.assertEqual(init.returncode, 0, init.stderr)
        manifest = subprocess.run(
            [sys.executable, tool, "account-manifest",
             "--state-dir", str(self.dir), "--now-epoch", str(NOW)],
            capture_output=True, text=True, env=env)
        self.assertEqual(manifest.returncode, 0, manifest.stderr)
        parsed = json.loads(manifest.stdout)
        self.assertEqual(CK.validate_account_aggregation(parsed, NOW), [])
        self.assertIn('"approved": 0', manifest.stderr)
        missing = subprocess.run(
            [sys.executable, tool, "announce"],
            capture_output=True, text=True, env=env)
        self.assertNotEqual(missing.returncode, 0)


if __name__ == "__main__":
    unittest.main()
