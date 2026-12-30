"""Single-device renewal with explicit enrollment and fail-closed upgrades."""
import argparse
import asyncio
import datetime as dt
import fcntl
import hashlib
import json
import logging
import os
import plistlib
import re
import resource
import shutil
import stat
import subprocess
import sys
import tempfile
import time
import unicodedata
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent
HOME = Path.home() / "Library/Application Support/ReSignKit"
STATE = HOME / "state.json"
BLOCK = HOME / "review"
JOB = "org.resignkit.renew"
AGENT = Path.home() / "Library/LaunchAgents" / (JOB + ".plist")
WINDOW = 72 * 3600


class Stop(Exception):
    pass


def require(ok, message):
    if not ok:
        raise Stop(message)


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def inspect_ipa(path):
    seen = set()
    with zipfile.ZipFile(path) as archive:
        require(sum(x.file_size for x in archive.infolist()) < 8 * 1024**3, "IPA too large")
        for x in archive.infolist():
            name = x.filename.rstrip("/")
            key = unicodedata.normalize("NFD", name.casefold())
            require(key not in seen and not stat.S_ISLNK(x.external_attr >> 16)
                    and not set(name.split("/")) & {"", ".", ".."}
                    and "\\" not in name and not x.flag_bits & 1, "Unsupported ZIP entry")
            seen.add(key)
        apps = {n.split("/")[1] for n in seen if n.startswith("payload/")}
        require(len(apps) == 1 and next(iter(apps)).endswith(".app"), "Expected one app")
        info, = [f for f in archive.namelist() if re.fullmatch(r"Payload/[^/]+\.app/Info.plist", f)]
        require(archive.getinfo(info).file_size < 4 * 1024**2, "Oversized plist")
        bid = plistlib.loads(archive.read(info))["CFBundleIdentifier"]
        require(re.fullmatch(r"[A-Za-z0-9.-]+", bid), "Invalid ID")
        return bid


def certs(profile):
    from cryptography import x509
    return sorted(format(x509.load_der_x509_certificate(c).serial_number, "X")
                  for c in profile["DeveloperCertificates"])


def expiry(profile):
    return int(profile["ExpirationDate"].replace(tzinfo=dt.timezone.utc).timestamp())


async def connect(c):
    from pymobiledevice3.lockdown import create_using_tcp
    from pymobiledevice3.pair_records import get_usbmux_pairing_record
    record = await get_usbmux_pairing_record(identifier=c["device"])
    require(record, "Pair with Finder first")
    return await create_using_tcp(c["host"], identifier=c["device"], autopair=False,
                                  pair_record=record)


async def snapshot(c):
    from pymobiledevice3.services.installation_proxy import InstallationProxyService
    from pymobiledevice3.services.misagent import MisagentService
    async with await connect(c) as ld:
        require(ld.paired and ld.udid == c["device"], "Device mismatch")
        async with InstallationProxyService(ld) as service:
            apps = await service.lookup()
        matches = [(k, v) for k, v in apps.items()
                   if k == c["source"] + "." + v.get("Entitlements", {}).get(
                       "com.apple.developer.team-identifier", "")]
        require(len(matches) == 1, "Expected one existing iLoader installation")
        bid, app = matches[0]
        ent = app["Entitlements"]
        team = ent["com.apple.developer.team-identifier"]
        require(re.fullmatch("[A-Z0-9]{10}", team)
                and ent["application-identifier"] == team + "." + bid, "App identity mismatch")
        async with MisagentService(ld) as svc:
            profiles = [p for row in await svc.copy_all() for p in vars(row).values()
                        if isinstance(p, dict) and p.get("Entitlements", {}).get(
                            "application-identifier") == ent["application-identifier"]
                        and c["device"] in p.get("ProvisionedDevices", [])]
        require(profiles, "No matching profile")
        profile = max(profiles, key=expiry)
        return dict(team=team, bid=bid, profile=profile["UUID"], expires=expiry(profile),
                    serials=certs(profile), entitlements=plistlib.dumps(ent).hex(),
                    path=app["Path"])


def read(c):
    return asyncio.run(asyncio.wait_for(snapshot(c), 45))


def same(c, live):
    return all(c[k] == live[k] for k in live)


def helper(c, mode, folder):
    run = subprocess.run([str(ROOT / "resignkit"), mode, c["team"], ",".join(c["serials"])],
                         cwd=folder, env={**os.environ, "TMPDIR": str(folder)},
                         timeout=900, stderr=subprocess.DEVNULL)
    require(not run.returncode, "Signer stopped. Check the last stage.")


def tool(*args):
    return subprocess.check_output(args, stderr=subprocess.DEVNULL, timeout=300)


def validate(c, app, folder):
    from cryptography import x509
    tool("/usr/bin/codesign", "--verify", "--deep", "--strict", app)
    expected = plistlib.loads(bytes.fromhex(c["entitlements"]))
    for bundle in [app, *app.rglob("*.appex")]:
        bid = plistlib.loads((bundle / "Info.plist").read_bytes())["CFBundleIdentifier"]
        require(bid == c["bid"] if bundle == app else bid.startswith(c["bid"] + "."),
                "Unexpected bundle")
        ent = plistlib.loads(tool("/usr/bin/codesign", "-d", "--xml", "--entitlements", "-", bundle))
        require(ent["application-identifier"] == expected["application-identifier"]
                and ent["com.apple.developer.team-identifier"] == c["team"], "Wrong identity")
        if bundle == app:
            require(ent == expected, "Entitlements changed")
        profile = plistlib.loads(tool("/usr/bin/security", "cms", "-D", "-i",
                                     bundle / "embedded.mobileprovision"))
        tool("/usr/bin/codesign", "-d", "--extract-certificates=" + str(folder / "leaf-"), bundle)
        leaf = (folder / "leaf-0").read_bytes()
        serial = format(x509.load_der_x509_certificate(leaf).serial_number, "X")
        require(serial in c["serials"] and leaf in profile["DeveloperCertificates"]
                and c["device"] in profile["ProvisionedDevices"]
                and profile["Entitlements"]["application-identifier"] == ent["application-identifier"]
                and expiry(profile) > max(c["expires"], time.time()) + 300, "Profile did not renew")
        if bundle == app:
            primary = profile
        else:
            require(primary["UUID"] == profile["UUID"], "Separate extension profiles unsupported")
    return primary


async def upgrade(c, archive):
    from pymobiledevice3.services.installation_proxy import InstallationProxyService
    async with await connect(c) as ld:
        require(ld.paired and ld.udid == c["device"], "Device mismatch")
        async with InstallationProxyService(ld) as service:
            await service.install_from_local(str(archive), cmd="Upgrade")


def save(c):
    temp = HOME / "state.next"
    temp.write_text(json.dumps(c))
    temp.replace(STATE)


def due(c):
    return c["expires"] - time.time() <= WINDOW


def renew(c):
    require(not BLOCK.exists(), "Paused. Inspect the device and run resume if unchanged.")
    if not due(c):
        print("Outside renewal window")
        return
    require(same(c, read(c)), "Installation changed. Inspect and re-enroll.")
    with tempfile.TemporaryDirectory(dir=HOME) as work:
        folder = Path(work)
        ipa = folder / "Input.ipa"
        shutil.copyfile(c["ipa"], ipa)
        require(digest(ipa) == c["sha"] and inspect_ipa(ipa) == c["source"], "IPA changed")
        BLOCK.touch(exist_ok=False)
        helper(c, "sign", folder)
        payload = folder / "Input.ipa_extracted/Payload"
        app, = payload.glob("*.app")
        profile = validate(c, app, folder)
        archive = folder / "Signed.ipa"
        tool("/usr/bin/ditto", "-c", "-k", "--norsrc", "--keepParent", payload, archive)
        require(same(c, read(c)), "Installation changed during signing")
        asyncio.run(asyncio.wait_for(upgrade(c, archive), 900))
        time.sleep(8)
        post = read(c)
        require(post["profile"] == profile["UUID"] and post["expires"] == expiry(profile)
                and post["path"] != c["path"] and post["bid"] == c["bid"]
                and post["entitlements"] == c["entitlements"], "Verify installation manually")
        save({**c, **post})
        BLOCK.unlink()
        print("Renewal verified")


def schedule(enable):
    domain = f"gui/{os.getuid()}"
    if enable:
        require(STATE.exists() and not BLOCK.exists(), "Enroll and resolve errors first")
        AGENT.parent.mkdir(parents=True, exist_ok=True)
        with AGENT.open("xb") as f:
            plistlib.dump(dict(Label=JOB, ProgramArguments=[sys.executable, "-I", str(ROOT / "renew.py"),
                            "run"], StartInterval=900, ProcessType="Background",
                            StandardOutPath=str(HOME / "schedule.log"),
                            StandardErrorPath=str(HOME / "schedule.log")), f)
        try:
            tool("/bin/launchctl", "bootstrap", domain, AGENT)
        except Exception:
            AGENT.unlink()
            raise
    else:
        if AGENT.exists():
            tool("/bin/launchctl", "bootout", domain, AGENT)
            AGENT.unlink()
    print("Enabled" if enable else "Disabled")


def main():
    logging.disable(logging.CRITICAL)
    os.umask(0o077)
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices="enroll login cached-check status clear check run resume enable disable".split())
    parser.add_argument("--ipa", type=Path)
    parser.add_argument("--host")
    parser.add_argument("--device")
    args = parser.parse_args()
    HOME.mkdir(mode=0o700, parents=True, exist_ok=True)
    with (HOME / "lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        action = args.action
        if action in ("enable", "disable"):
            return schedule(action == "enable")
        if action == "enroll":
            require(not AGENT.exists(), "Disable scheduling before enrollment")
            require(args.ipa and args.host and args.device, "Supply --ipa --host --device")
            require(re.fullmatch("[A-Za-z0-9-]{16,64}", args.device), "Invalid UDID")
            ipa = args.ipa.resolve(strict=True)
            c = dict(source=inspect_ipa(ipa), ipa=str(ipa), sha=digest(ipa),
                     host=args.host, device=args.device)
            live = read(c)
            save({**c, **live})
            BLOCK.unlink(missing_ok=True)
            print("Enrolled. No installation performed.")
            return
        require(STATE.exists(), "Enroll first")
        c = json.loads(STATE.read_text())
        if action == "run":
            return renew(c)
        if action in ("resume", "check"):
            require(same(c, read(c)) and digest(Path(c["ipa"])) == c["sha"], "Re-enroll after review")
            if action == "resume":
                BLOCK.unlink(missing_ok=True)
            print("Device and IPA match")
            return
        if action == "status":
            print("Profile expiry", dt.datetime.fromtimestamp(c["expires"], dt.timezone.utc))
            print("Paused", BLOCK.exists(), "Agent installed", AGENT.exists())
        with tempfile.TemporaryDirectory(dir=HOME) as work:
            helper(c, action, Path(work))


if __name__ == "__main__":
    try:
        main()
    except Stop as error:
        sys.exit(str(error))
    except Exception as error:
        sys.exit("Stopped: " + type(error).__name__ + ". Check pairing, files and Keychain.")
