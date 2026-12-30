import json, os, pathlib, plistlib, subprocess, sys, tempfile, unittest, zipfile
engine = pathlib.Path(sys.argv.pop(1)).resolve()
class Archive(unittest.TestCase):
    def probe(self, extra=None):
        with tempfile.TemporaryDirectory() as folder:
            with zipfile.ZipFile(os.path.join(folder,"Input.ipa"),"w") as z:
                z.writestr("Payload/Sample.app/Info.plist",plistlib.dumps(dict(CFBundleIdentifier="org.example.sample",CFBundleVersion="1",CFBundleDisplayName="示例应用")))
                if extra: z.writestr(extra,b"")
            return subprocess.run([engine,"inspect"],cwd=folder,capture_output=True,env={"PATH":"/usr/bin:/bin","HOME":folder,"TMPDIR":folder})
    def test_info(self):
        p=self.probe("Payload/Sample.app/PlugIns/Share.appex/Info.plist")
        self.assertEqual(p.returncode,0)
        data=json.loads(p.stdout.split(b"RESULT ")[1])
        self.assertEqual(data["extensions"],1)
        self.assertEqual(data["name"],"示例应用")
        self.assertEqual(len(data["sha"]),64)
    def test_invalid(self):
        for name in ("../bad","/absolute","a\\b","payload/sample.app/info.plist","Payload/Other.app/Info.plist"):
            self.assertNotEqual(self.probe(name).returncode,0)
    def test_link(self):
        info=zipfile.ZipInfo("Payload/Sample.app/link")
        info.external_attr=0o120777 << 16
        self.assertNotEqual(self.probe(info).returncode,0)
if __name__=="__main__": unittest.main()
