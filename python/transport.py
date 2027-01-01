"""Local paired device transport. Only the signed archive and public app state cross this boundary."""
import asyncio, hashlib, ipaddress, json, os, plistlib, socket, struct, sys, uuid
from pathlib import Path
from pymobiledevice3.lockdown import create_using_tcp, create_using_usbmux
from pymobiledevice3.services.afc import AfcService, AfcError, AfcException
from pymobiledevice3.services.installation_proxy import InstallationProxyService
from pymobiledevice3.services.misagent import MisagentService

def stage(name):
    print("STAGE", name, flush=True)

def pair(uid):
    data=plistlib.dumps(dict(MessageType="ReadPairRecord",PairRecordID=uid))
    with socket.socket(socket.AF_UNIX) as s:
        s.settimeout(5)
        s.connect("/var/run/usbmuxd")
        s.sendall(struct.pack("<IIII",len(data)+16,1,8,1)+data)
        with s.makefile("rb") as f:
            size=struct.unpack("<I",f.read(4))[0]
            if not 16<size<2**22: raise ValueError("mux")
            f.read(12)
            return plistlib.loads(plistlib.loads(f.read(size-16))["PairRecordData"])

async def connect(q):
    uid=q["device"]
    for h in dict.fromkeys(q["hosts"]+[None]):
        try:
            async with asyncio.timeout(9):
                if h:
                    ip=ipaddress.ip_address(socket.gethostbyname(h))
                    if not ip.is_private or ip.is_loopback: continue
                    ld=await create_using_tcp(str(ip),identifier=uid,autopair=False,pair_record=pair(uid))
                else:
                    ld=await create_using_usbmux(serial=uid,autopair=False)
                if ld.paired and ld.udid==uid: return ld,h or ""
                await ld.close()
        except Exception as exc:
            print("TRACE connect",type(exc).__name__,flush=True)
    raise ConnectionError("device")

async def lookup(s,b):
    a=(await s.lookup()).get(b)
    if a is None: return None
    if a["CFBundleIdentifier"]!=b: raise ValueError("bundle")
    return [a["Path"],a["Entitlements"],a["CFBundleVersion"],a.get("CFBundleShortVersionString","?"),a.get("ProfileValidated") is True,hashlib.sha256(a.get("SignerIdentity","").encode()).hexdigest()]

async def snapshot(q):
    ld,h=await connect(q)
    async with ld:
        stage("read_device")
        async with InstallationProxyService(ld) as s:
            a=await lookup(s,q["bid"])
        stage("read_profile")
        async with MisagentService(ld) as m:
            profiles=[p.buf for p in await m.copy_all() if q["bid"] in p.plist.get("Entitlements",{}).get("application-identifier","")]
        path=Path("profiles.plist")
        path.write_bytes(plistlib.dumps(profiles,fmt=plistlib.FMT_BINARY))
        print("DATA",json.dumps(dict(app=a,host=h,name=ld.all_values.get("DeviceName","iPad"))),flush=True)

class Progress:
    def __init__(self,total):
        self.size=total
        self.done=0
        self.next=10
    def update(self,n):
        self.done+=n
        while self.next<100 and self.done*100>=self.next*self.size:
            stage("upload_"+str(self.next))
            self.next+=10

async def mux_client(uid):
    # Use the system-managed connection (USB or Wi-Fi) without starting
    # a second TCP heartbeat for the same host.
    try:
        async with asyncio.timeout(5):
            client = await create_using_usbmux(serial=uid, autopair=False)
            if client.paired and client.udid == uid:
                return client
            await client.close()
    except Exception as exc:
        print("TRACE mux", type(exc).__name__, flush=True)
    return None


async def upload_client(q, prefer_mux=True):
    uid = q["device"]
    if prefer_mux:
        client = await mux_client(uid)
        if client is not None:
            return client, "mux"

    # A direct lockdown connection can wake a sleeping device. Allow
    # Bonjour to catch up before starting AFC (which starts a heartbeat).
    client, host = await connect(q)
    if not host:
        return client, "mux"
    if prefer_mux:
        try:
            await asyncio.sleep(3)
            mux = await mux_client(uid)
        except BaseException:
            await client.close()
            raise
        if mux is not None:
            try:
                await client.close()
            except BaseException:
                await mux.close()
                raise
            return mux, "mux"
    return client, "tcp"


RETRY_DELAYS = (2, 5, 10, 20, 30)
FATAL_AFC = {AfcError.NO_SPACE_LEFT, AfcError.PERM_DENIED,
             AfcError.INVALID_ARG, AfcError.OBJECT_IS_DIR}


async def upload(q, remote, data, test):
    # Bound the entire retry loop, including discovery and verification.
    async with asyncio.timeout(330):
        await upload_attempts(q, remote, data, test)


async def upload_attempts(q, remote, data, test):
    progress = Progress(len(data))
    cut = test and q.get("cut", False)
    failures = 0
    prefer_mux = True
    while True:
        if failures:
            stage("afc_retry")
            await asyncio.sleep(RETRY_DELAYS[min(failures, len(RETRY_DELAYS))-1])
        previous = progress.done
        route = "discovery"
        try:
            ld, route = await upload_client(q, prefer_mux)
            print("TRACE afc_route", route, flush=True)
            async with ld, AfcService(ld) as af:
                await af.makedirs("/PublicStaging")
                handle=await af.fopen(remote,"r+")
                size=int((await af.stat(remote))["st_size"])
                start=min(progress.done,size)
                if size>len(data): raise ValueError("oversize")
                if start:
                    # Never trust a partial write past the last acknowledged chunk.
                    try:
                        digest = await af.get_file_hash_range(remote, 0, start)
                    except AfcException as exc:
                        if exc.status != AfcError.OP_NOT_SUPPORTED:
                            raise
                        digest = None
                    if digest != hashlib.sha1(memoryview(data)[:start]).digest():
                        start = 0
                        progress = Progress(len(data))
                        print("TRACE afc_restart prefix", flush=True)
                if start:
                    await af.fseek(handle,start)
                    stage("resume_"+str(start//1048576))
                stage("transfer")
                progress.done=start
                while progress.done<len(data):
                    chunk=data[progress.done:progress.done+4*1024**2]
                    await asyncio.wait_for(af.fwrite(handle,chunk),30)
                    progress.update(len(chunk))
                    if cut and progress.done>=len(data)*.30:
                        cut=False
                        raise ConnectionError("simulated")
                stage("afc_close")
                await af.fclose(handle)
                stage("afc_size")
                if int((await af.stat(remote))["st_size"])!=len(data): raise ValueError("size")
                if await af.get_file_hash(remote)!=hashlib.sha1(data).digest(): raise ValueError("content")
                if test:
                    await af.rm_single(remote)
                    print("TEST verified",len(data),flush=True)
                return
        except ValueError: raise
        except Exception as exc:
            status = getattr(exc, "status", None)
            print("TRACE upload", route, type(exc).__name__, status,
                  "confirmed", progress.done, flush=True)
            if isinstance(exc, AfcException) and status in FATAL_AFC:
                raise
            failures = 1 if progress.done > previous else failures + 1
            # Keep using mux after progress. Only try direct TCP after
            # repeated stalls on an advertised but unusable mux endpoint.
            prefer_mux = not (route == "mux" and failures >= 2 and q["hosts"])

async def deploy(q,test):
    remote="/PublicStaging/rkpy-"+uuid.uuid4().hex+".ipa"
    data=Path("Upgrade.ipa").read_bytes()
    if not data: raise ValueError("empty")
    submitted=False
    created=False
    try:
        stage("afc_open")
        created=True
        await upload(q,remote,data,test)
        if test:
            created=False
            return
        stage("precheck")
        ld,h=await connect(q)
        async with ld, InstallationProxyService(ld) as svc:
            if await lookup(svc,q["bid"])!=q["before"]:
                stage("installation_changed")
                raise ValueError("changed")
            print("READY",flush=True)
            if sys.stdin.readline().strip()!="COMMIT": raise ValueError("aborted")
            stage("write")
            submitted=True
            try:
                async with asyncio.timeout(180):
                    await svc.send_package("Upgrade" if q["before"] else "Install",{},None,remote)
                stage("after")
            except Exception as exc:
                print("TRACE receipt",type(exc).__name__,flush=True)
                stage("receipt_timeout" if isinstance(exc,TimeoutError) else "receipt_missing")
                stage("reconcile")
                return
            submitted=False
    finally:
        if created and not submitted:
            try:
                async with asyncio.timeout(15):
                    ld,_=await connect(q)
                    async with ld, AfcService(ld) as af: await af.rm(remote)
            except Exception: print("TRACE cleanup deferred",flush=True)

async def main():
    q=json.loads(sys.stdin.readline())
    if q["op"]=="snapshot":
        async with asyncio.timeout(50): await snapshot(q)
    elif q["op"] in ("test","deploy"): await deploy(q,q["op"]=="test")
    else: raise ValueError("invalid command")

if __name__=="__main__":
    os.umask(0o077)
    asyncio.run(main())
