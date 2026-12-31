"""Local paired device transport. Only the signed archive and public app state cross this boundary."""
import asyncio, hashlib, ipaddress, json, os, plistlib, socket, struct, sys, uuid
from pathlib import Path
from pymobiledevice3.lockdown import create_using_tcp, create_using_usbmux
from pymobiledevice3.services.afc import AfcService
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

async def upload(q,remote,data,test):
    progress=Progress(len(data))
    cut=test and q.get("cut",False)
    for attempt in range(4):
        try:
            if attempt:
                stage("afc_retry")
                await asyncio.sleep(2)
            ld,_=await connect(q)
            async with ld, AfcService(ld) as af:
                await af.makedirs("/PublicStaging")
                handle=await af.fopen(remote,"r+")
                size=int((await af.stat(remote))["st_size"])
                start=min(progress.done,size)
                if size>len(data): raise ValueError("oversize")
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
            print("TRACE upload",type(exc).__name__,flush=True)
            if attempt==3: raise

async def deploy(q,test):
    remote="/PublicStaging/rkpy-"+uuid.uuid4().hex+".ipa"
    data=Path("Upgrade.ipa").read_bytes()
    if not data: raise ValueError("empty")
    submitted=False
    created=False
    try:
        stage("afc_open")
        created=True
        async with asyncio.timeout(330): await upload(q,remote,data,test)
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
