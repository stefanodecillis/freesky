"""Nothing of a secret may get out of scripts/release/macos.sh: the logs of a release and its files are public.

The secrets here are made up and easy to find again. Only on a Mac, with the script as it is. What would build or sign
FreeSky, ask Apple or change the settings of whoever runs this has a stand-in.
"""

import base64
import contextlib
import os
import pathlib
import plistlib
import re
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

# Each notes which of the secrets lie around while it runs. What it would do for real is left out.
NOTE = """#!/bin/bash
note() {{
    local found=""
    for name in certificate.p12 api-key.p8 release.keychain-db; do
        for file in "{root}"/runner/*/"$name"; do [[ ! -e "$file" ]] || found+=" $name"; done
    done
    echo "$1:$found" >> "{root}/notes"
    [[ ! -e "{root}/stop at $1" ]] || {{ touch "{root}/stopped"; sleep 30; }}
}}
"""
BUILD = NOTE + """
note build
echo building; env
[[ ! -e "{root}/fails" ]] || exit 1
while [[ "$1" != --output ]]; do shift; done
/usr/bin/ditto "{made}/FreeSky.app" "$2"
"""
STANDINS = {
    # The list of keychains belongs to whoever runs this, and nobody trusts a certificate that was made for a test.
    "security": """#!/bin/bash
printf '%s\\n' "$*" >> "{root}/commands"
if [[ "$1" == list-keychains && "$*" == *" -s"* ]]; then exit 0; fi
if [[ "$1" == find-identity && -e "{root}/alone" ]]; then exit 0; fi
if [[ "$1" == find-identity ]]; then exec /usr/bin/security find-identity "${{@:3}}"; fi
exec /usr/bin/security "$@"
""",
    "codesign": NOTE + """
case "$*" in
    -dv*) echo TeamIdentifier=SOMETEAM >&2 ;;
    *-R=*)
        note verify
        # What Apple has signed for itself does not fit. Anything else than "3" would be a rule that cannot be read.
        /usr/bin/codesign "${{@:1:$#-1}}" /bin/ls 2>/dev/null
        [[ $? == 3 && ! -e "{root}/not for the public" ]] ;;
    *--verify*) note verify ;;
    *) note sign ;;
esac
""",
    "xcrun": NOTE + """
[[ "$1" != notarytool ]] || echo '{{"id": "1", "status": "Accepted"}}'
note "$1"
""",
    "spctl": NOTE + "note spctl\n",
    # Fetches what signs the list of versions. The scripts of ours it runs as they are.
    "swift": NOTE + """
[[ "$1" == package ]] || exec /usr/bin/swift "$@"
note fetch
while [[ "$1" != --scratch-path ]]; do shift; done
mkdir -p "$2/artifacts/sparkle/Sparkle/bin"
cp "{root}/bin/sign_update" "$2/artifacts/sparkle/Sparkle/bin/"
""",
    "sign_update": NOTE + """
note list
[[ "$*" == *appcast.xml ]] || echo 'sparkle:edSignature="c2lnbmF0dXJl" length="9"'
""",
    "curl": """#!/bin/bash
while [[ "$1" != -o ]]; do shift; done
echo "not from Apple" > "$2"
""",
    # There is only one Rust for all tests, and two that add to it at the same time get in each other's way.
    "rustup": """#!/bin/bash
[[ "$*" == "target add aarch64-apple-darwin x86_64-apple-darwin" ]]
""",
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
        program = cls.made / "FreeSky.app/Contents/MacOS/FreeSky"
        program.parent.mkdir(parents=True)
        source = cls.made / "program.c"
        source.write_text("int main(void) { return 0; }")
        subprocess.run(["clang", "-arch", "arm64", "-arch", "x86_64", source, "-o", program], check=True)
        with open(cls.made / "FreeSky.app/Contents/Info.plist", "wb") as file:
            plistlib.dump({"CFBundleIdentifier": "dev.freesky.FreeSky", "CFBundleShortVersionString": "0.1.0",
                           "CFBundleVersion": "1798389987", "LSMinimumSystemVersion": "14.0",
                           "SUPublicEDKey": cls.public}, file)
        # As a build leaves it.
        (cls.made / "between").mkdir()
        (cls.made / "content").mkdir()
        shutil.copytree(cls.made / "FreeSky.app", cls.made / "content/FreeSky.app")
        (cls.made / "content/window.tiff").write_bytes(b"a picture")
        subprocess.run(["ditto", "-c", "-k", cls.made / "content", cls.made / "between/FreeSky-unsigned.zip"], check=True)

    def setUp(self):
        self.root = pathlib.Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.root)
        for folder in ("scripts", "macos", "bin", "runner", "tmp", "out"):
            (self.root / folder).mkdir()
        shutil.copytree(RELEASE, self.root / "scripts/release", ignore=shutil.ignore_patterns("__pycache__"))
        for name in ("sign-app.sh", "FreeSky.entitlements"):
            shutil.copy(REPO / "macos" / name, self.root / "macos")
        for path, text in [("macos/build-app.sh", BUILD), *((f"bin/{name}", text) for name, text in STANDINS.items())]:
            (self.root / path).write_text(text.format(root=self.root, made=self.made))
            (self.root / path).chmod(0o755)

    def start(self, *how, what=None, **secrets):
        """Signs what was built, if `what` says nothing else."""
        environment = {
            "PATH": f"{self.root}/bin:{os.environ['PATH']}", "HOME": os.environ["HOME"],
            "RUNNER_TEMP": f"{self.root}/runner", "TMPDIR": f"{self.root}/tmp",
            "FREESKY_DOWNLOADS": "https://example.org", "FREESKY_NOTES_URL": "https://example.org",
        } | (secrets if what else self.all() | secrets)
        self.secrets = [value for name, value in environment.items() if name.startswith(("MACOS_", "UPDATE_"))]
        self.log = open(self.root / "log", "wb+")
        self.addCleanup(self.log.close)
        return subprocess.Popen(
            [*(how or ["/bin/bash"]), self.root / "scripts/release/macos.sh",
             *(what or ["sign", self.made / "between", self.root / "out"])],
            env=environment, stdin=subprocess.DEVNULL, stdout=self.log, stderr=subprocess.STDOUT, start_new_session=True,
            # Whoever runs the tests in the background has it ignored.
            preexec_fn=lambda: signal.signal(signal.SIGINT, signal.SIG_DFL),
        )

    def all(self):
        return {
            "MACOS_CERTIFICATE": base64.b64encode(self.p12).decode(), "MACOS_CERTIFICATE_PASSWORD": PASSWORD,
            "APPLE_API_KEY": API_KEY, "APPLE_API_KEY_ID": "SOMEKEYID", "APPLE_API_ISSUER": "some-issuer",
            "UPDATE_SIGNING_KEY": base64.b64encode(SEED).decode(),
        }

    def notes(self):
        """What ran, and what it could find then. Not twice, if nothing else ran in between."""
        lines = (self.root / "notes").read_text().splitlines()
        return [line for line, before in zip(lines, [None, *lines]) if line != before]

    def check(self, process, says, *, fails=True, out=()):
        """That it ends in this way, and that nothing is left or told."""
        code = process.wait(timeout=60)
        self.log.seek(0)
        log = self.log.read()
        self.assertEqual(code != 0, fails, log.decode(errors="replace"))
        self.assertIn(says, log.decode(errors="replace"))
        self.assertEqual(os.listdir(self.root / "runner"), [])
        self.assertEqual(sorted(os.listdir(self.root / "out")), sorted(out))
        self.secret(log)
        # Its own keychain has a password that nobody knows here. These commands take it, and may not be seen with it.
        commands = self.root / "commands"
        if commands.exists():
            self.assertNotRegex(commands.read_text(), "(create|unlock)-keychain|set-key-partition-list|canary")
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

    def test_from_the_build_to_the_list_of_versions(self):
        """Each secret is there only while it is needed, and none while anything of others runs."""
        between = self.root / "between"
        self.check(self.start(what=["build", between]), "not signed yet", fails=False)
        self.assertEqual(os.listdir(between), ["FreeSky-unsigned.zip"])
        self.assertEqual(self.notes(), ["build:"])
        (self.root / "notes").unlink()
        process = self.start(what=["sign", between, self.root / "out"], FREESKY_BUILD_NUMBER="1798389987", **self.all())
        self.check(process, "FreeSky 0.1.0 (1798389987, stable) is in", fails=False,
                   out=["FreeSky.dmg", "FreeSky-macos.zip", "appcast.xml"])
        self.assertEqual(self.notes(), [
            "fetch:", "sign: release.keychain-db", "verify: release.keychain-db", "notarytool: api-key.p8", "stapler:",
            "verify:", "stapler:", "spctl:", "sign: release.keychain-db", "notarytool: api-key.p8", "stapler:", "verify:",
            "stapler:", "spctl:", "list:",
        ])

    def test_nothing_is_built_where_the_secrets_are(self):
        """Taking them out of its environment does not help: every program can read how the others were started."""
        for what in (["build", self.root / "between"], [self.root / "out"]):
            for name, value in self.all().items():
                self.check(self.start(what=what, **{name: value}), f"could read {name}.")
        self.assertFalse((self.root / "notes").exists())
        self.assertFalse((self.root / "between").exists())

    def test_a_build_that_fails(self):
        (self.root / "fails").touch()
        self.check(self.start(what=["build", self.root / "between"]), "building")
        self.assertFalse((self.root / "between").exists())

    def test_something_else_than_a_build(self):
        between = self.root / "between"
        between.mkdir()
        self.check(self.start(what=["sign", between, self.root / "out"], **self.all()), "There is no ")
        content = self.root / "content"
        shutil.copytree(self.made / "content", content)
        for spoil in (lambda: (content / "more").touch(),
                      lambda: ((content / "more").unlink(), (content / "window.tiff").unlink(),
                               (content / "window.tiff").symlink_to("/etc/passwd"))):
            spoil()
            subprocess.run(["ditto", "-c", "-k", content, between / "FreeSky-unsigned.zip"], check=True)
            self.check(self.start(what=["sign", between, self.root / "out"], **self.all()), "Not what a build leaves is in")
        self.assertFalse((self.root / "notes").exists())

    def test_a_signature_that_freesky_would_not_take_for_its_own(self):
        """No version would ever update itself, and no trial of an update would show it: those do without."""
        (self.root / "not for the public").touch()
        self.check(self.start(), "never update itself")
        swift = (REPO / "macos/Sources/FreeSkyKit/Platform/UpdatePlace.swift").read_text()
        words = "".join(re.findall('"(.*)"', re.search(r'let rule = (.*(?:\n +\+ .*)*)', swift)[1]))
        script = (RELEASE / "macos.sh").read_text().replace("\\\n", "")
        self.assertEqual(re.search('FOR_THE_PUBLIC="(.*)"', script)[1], words)

    def test_another_build_than_the_one_of_this_run(self):
        self.check(self.start(FREESKY_BUILD_NUMBER="1798389988"), "is build 1798389987, and this should be 1798389988.")

    def test_a_shell_that_tells_everything(self):
        self.check(self.start("/bin/bash", "-xv"), "is in", fails=False, out=["FreeSky.dmg", "FreeSky-macos.zip", "appcast.xml"])

    def test_a_wrong_password(self):
        self.check(self.start(MACOS_CERTIFICATE_PASSWORD="canary wrong"), "Is MACOS_CERTIFICATE_PASSWORD right?")

    def test_a_certificate_that_only_says_it_is_from_apple(self):
        (self.root / "alone").touch()
        self.check(self.start(), "is not the one that is known. It is not used.")
        self.assertNotIn("apple.cer", (self.root / "commands").read_text())

    def test_secrets_that_are_none(self):
        nonsense = "canary, not a key"
        self.check(self.start(MACOS_CERTIFICATE=nonsense), "MACOS_CERTIFICATE")
        self.check(self.start(UPDATE_SIGNING_KEY=nonsense), "32 bytes")
        self.check(self.start(UPDATE_SIGNING_KEY=base64.b64encode(SEED[::-1]).decode()), "does not belong to the key")

    def abort(self, where, secret, how, tell):
        (self.root / f"stop at {where}").touch()
        process = self.start()
        while not (self.root / "stopped").exists():
            self.assertIsNone(process.poll())
            time.sleep(0.05)
        folder, = (self.root / "runner").iterdir()
        self.assertEqual(folder.stat().st_mode & 0o777, 0o700)
        self.assertIn(secret, os.listdir(folder))
        began = time.monotonic()
        tell(process.pid, how)
        process.wait(timeout=60)
        self.assertLess(time.monotonic() - began, 2)
        self.check(process, "Signing")
        with contextlib.suppress(ProcessLookupError):
            os.killpg(process.pid, signal.SIGKILL)

    # By GitHub only the script is told, and it gets two and a half seconds. Ctrl-C reaches everything at once.
    def test_an_abort_while_apple_looks_at_it(self):
        self.abort("notarytool", "api-key.p8", signal.SIGTERM, os.kill)

    def test_a_terminal_that_goes_away(self):
        self.abort("notarytool", "api-key.p8", signal.SIGHUP, os.kill)

    def test_ctrl_c(self):
        self.abort("notarytool", "api-key.p8", signal.SIGINT, os.killpg)

    def test_an_abort_while_it_is_signed(self):
        self.abort("sign", "release.keychain-db", signal.SIGTERM, os.kill)

    def test_a_folder_with_something_else_in_it(self):
        (self.root / "out/notes.txt").write_text("")
        process = self.start()
        self.assertNotEqual(process.wait(timeout=60), 0)
        self.assertIn("notes.txt", (self.root / "log").read_text())
        self.assertFalse((self.root / "notes").exists())


if __name__ == "__main__":
    unittest.main()
