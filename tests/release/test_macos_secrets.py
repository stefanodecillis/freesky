"""Nothing of a secret may get out of scripts/release/macos.sh: the logs of a release and its files are public.

The secrets here are made up and easy to find again. Only on a Mac, with the script as it is. What would build
FreeSky, ask Apple or change the settings of whoever runs this has a stand-in.
"""

import base64
import contextlib
import os
import pathlib
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import unittest

REPO = pathlib.Path(__file__).resolve().parents[2]
RELEASE = REPO / "scripts/release"
# With everything that a shell might take for its own.
PASSWORD = 'canary "pass\\word" $HOME `id` \'it\' #1'
API_KEY = "-----BEGIN PRIVATE KEY-----\ncanaryAPIkeyCANARYapiKEYcanary0123456789\n-----END PRIVATE KEY-----"
SEED = b"canary seed of thirty-two bytes!"

# It says everything that it can find out about the run, as a program with bad intentions or a broken one would.
BUILD = """#!/bin/bash
UPDATE_KEY="{key}"
echo building; env; ps -axww -o pgid=,command= | grep "^ *$(ps -o pgid= -p $$ | xargs) "
touch "{root}/building"
{then}
"""
STANDINS = {
    # The list of keychains belongs to whoever runs this, and nobody trusts a certificate that was made for a test.
    "security": """#!/bin/bash
printf '%s\\n' "$*" >> "{root}/commands"
if [[ "$1" == list-keychains && "$*" == *" -s"* ]]; then exit 0; fi
if [[ "$1" == find-identity ]]; then exec /usr/bin/security find-identity "${{@:3}}"; fi
exec /usr/bin/security "$@"
""",
    "curl": "#!/bin/bash\nexit 1\n",
}


@unittest.skipUnless(sys.platform == "darwin", "needs the tools of macOS")
class NothingGetsOut(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.made = pathlib.Path(tempfile.mkdtemp())
        cls.addClassCleanup(shutil.rmtree, cls.made)
        key, certificate, bundle = (cls.made / name for name in ("key.pem", "certificate.pem", "bundle.p12"))
        openssl = lambda *arguments, **more: subprocess.run(
            ["/usr/bin/openssl", *arguments], check=True, capture_output=True, **more
        )
        settings = cls.made / "settings"
        settings.write_text(
            "[req]\ndistinguished_name=who\nx509_extensions=what\nprompt=no\n[who]\n"
            "CN=Developer ID Application: Nobody (CANARYTEAM)\n[what]\nextendedKeyUsage=critical,codeSigning\n"
        )
        openssl("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2", "-config", settings, "-keyout", key,
                "-out", certificate)
        openssl("pkcs12", "-export", "-inkey", key, "-in", certificate, "-out", bundle, "-passout", "stdin",
                input=PASSWORD.encode())
        cls.p12 = bundle.read_bytes()
        cls.private = "".join(key.read_text().splitlines()[1:-1])
        cls.public = subprocess.run(
            ["swift", RELEASE / "public-key.swift"], input=base64.b64encode(SEED), check=True, capture_output=True
        ).stdout.decode().strip()

    def setUp(self):
        self.root = pathlib.Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.root)
        for folder in ("scripts", "macos", "bin", "runner", "tmp", "out"):
            (self.root / folder).mkdir()
        shutil.copytree(RELEASE, self.root / "scripts/release", ignore=shutil.ignore_patterns("__pycache__"))
        for name, text in STANDINS.items():
            self.program(self.root / "bin" / name, text.format(root=self.root))
        self.build("exit 1")

    def program(self, path, text):
        path.write_text(text)
        path.chmod(0o755)

    def build(self, then):
        self.program(self.root / "macos/build-app.sh", BUILD.format(key=self.public, root=self.root, then=then))

    def start(self, *how, **secrets):
        environment = {
            "PATH": f"{self.root}/bin:{os.environ['PATH']}", "HOME": os.environ["HOME"],
            "RUNNER_TEMP": f"{self.root}/runner", "TMPDIR": f"{self.root}/tmp",
            "FREESKY_DOWNLOADS": "https://example.org", "FREESKY_NOTES_URL": "https://example.org",
            "MACOS_CERTIFICATE": base64.b64encode(self.p12).decode(), "MACOS_CERTIFICATE_PASSWORD": PASSWORD,
            "APPLE_API_KEY": API_KEY, "APPLE_API_KEY_ID": "SOMEKEYID", "APPLE_API_ISSUER": "some-issuer",
            "UPDATE_SIGNING_KEY": base64.b64encode(SEED).decode(),
        } | secrets
        self.secrets = [value for name, value in environment.items() if name.startswith(("MACOS_", "UPDATE_"))]
        self.log = open(self.root / "log", "wb+")
        self.addCleanup(self.log.close)
        return subprocess.Popen(
            [*(how or ["/bin/bash"]), self.root / "scripts/release/macos.sh", self.root / "out"],
            env=environment, stdin=subprocess.DEVNULL, stdout=self.log, stderr=subprocess.STDOUT, start_new_session=True,
        )

    def check(self, process, says, *, fails=True):
        """That it ends in this way, and that nothing is left or told."""
        code = process.wait(timeout=60)
        self.log.seek(0)
        log = self.log.read()
        self.assertEqual(code != 0, fails, log.decode(errors="replace"))
        self.assertIn(says, log.decode(errors="replace"))
        self.assertEqual(os.listdir(self.root / "runner"), [])
        self.assertEqual(os.listdir(self.root / "out"), [])
        self.secret(log)
        # Its own keychain has a password that nobody knows here. These commands take it, and may not be seen with it.
        commands = self.root / "commands"
        if commands.exists():
            self.assertNotRegex(commands.read_text(), "(create|unlock)-keychain|set-key-partition-list")
        # The programs of others leave something there, but nothing of this.
        for file in [commands, *(self.root / "tmp").rglob("*")]:
            if file.is_file():
                self.secret(file.read_bytes())

    def secret(self, told):
        """GitHub hides the exact value of a secret and nothing that is made from it, so this looks for pieces as well."""
        raw = [value.encode() for value in self.secrets] + [self.p12, SEED, b"canary", b"CANARYapi"]
        pieces = {self.private[start:start + 24].encode() for start in range(0, len(self.private) - 24, 24)}
        for value in raw:
            for form in (value, base64.b64encode(value), value.hex().encode(), value.hex().upper().encode()):
                pieces |= {form[start:start + 24] for start in range(0, max(1, len(form) - 24), 24)}
        for piece in pieces:
            self.assertNotIn(piece, told)

    def test_a_build_that_fails(self):
        self.check(self.start(), "building")

    def test_a_shell_that_tells_everything(self):
        self.check(self.start("/bin/bash", "-xv"), "building")

    def test_a_wrong_password(self):
        self.check(self.start(MACOS_CERTIFICATE_PASSWORD="canary wrong"), "Is MACOS_CERTIFICATE_PASSWORD right?")

    def test_secrets_that_are_none(self):
        nonsense = "canary, not a key"
        self.check(self.start(MACOS_CERTIFICATE=nonsense), "MACOS_CERTIFICATE")
        self.check(self.start(UPDATE_SIGNING_KEY=nonsense), "32 bytes")
        self.check(self.start(UPDATE_SIGNING_KEY=base64.b64encode(SEED[::-1]).decode()), "does not belong to the key")

    def test_an_abort_in_the_middle(self):
        self.build("sleep 30")
        # By GitHub only the script is told, and it gets two and a half seconds. Ctrl-C reaches everything at once.
        for how, tell in ((signal.SIGTERM, os.kill), (signal.SIGHUP, os.kill), (signal.SIGINT, os.killpg)):
            process = self.start()
            building = self.root / "building"
            while not building.exists():
                self.assertIsNone(process.poll())
                time.sleep(0.05)
            building.unlink()
            folder, = (self.root / "runner").iterdir()
            self.assertEqual(folder.stat().st_mode & 0o777, 0o700)
            began = time.monotonic()
            tell(process.pid, how)
            process.wait(timeout=60)
            self.assertLess(time.monotonic() - began, 2)
            self.check(process, "building")
            with contextlib.suppress(ProcessLookupError):
                os.killpg(process.pid, signal.SIGKILL)

    def test_a_folder_with_something_else_in_it(self):
        (self.root / "out/notes.txt").write_text("")
        process = self.start()
        self.assertNotEqual(process.wait(timeout=60), 0)
        self.assertIn("notes.txt", (self.root / "log").read_text())
        self.assertFalse((self.root / "building").exists())


if __name__ == "__main__":
    unittest.main()
