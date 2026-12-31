import datetime,os,subprocess,sys,json,pathlib
from cryptography import x509
from cryptography.hazmat.primitives import hashes,serialization as s
from cryptography.hazmat.primitives.asymmetric import rsa
from cryptography.hazmat.primitives.serialization import pkcs12
tool=pathlib.Path(sys.argv[1]).resolve()
def fixture(expired=False):
    key=rsa.generate_private_key(65537,2048)
    name=x509.Name([x509.NameAttribute(x509.NameOID.COMMON_NAME,"Temporary Identity")])
    now=datetime.datetime.now(datetime.timezone.utc)
    cert=(x509.CertificateBuilder().subject_name(name).issuer_name(name).public_key(key.public_key())
          .serial_number(10).not_valid_before(now-datetime.timedelta(days=2))
          .not_valid_after(now+datetime.timedelta(days=-1 if expired else 2)).sign(key,hashes.SHA256()))
    return key.private_bytes(s.Encoding.DER,s.PrivateFormat.PKCS8,s.NoEncryption()),cert.public_bytes(s.Encoding.DER)
def attempt(mode,pw,source,cert,ok):
    out=subprocess.run([sys.executable,'-I','-B',tool,mode],input=pw+b'\n'+json.dumps([cert.hex()]).encode()+b'\n'+source,capture_output=True)
    assert (out.returncode==0)==ok and not out.stderr
    if not ok:assert not out.stdout
    return out.stdout
k,c=fixture();k2,c2=fixture();ke,ce=fixture(True)
pw=os.urandom(16).hex().encode()+'临时'.encode()
archive=attempt('export',pw,k,c,True)
assert k not in archive
assert attempt('import',pw,archive,c,True)==k
attempt('import',b'wrong',archive,c,False)
attempt('import',pw,archive,c2,False)
attempt('import',pw,archive[:100],c,False)
attempt('export',pw,k2,c,False)
attempt('export',pw,ke,ce,False)
attempt('export',b'123',k,c,False)
try: pkcs12.load_key_and_certificates(archive,None)
except ValueError: pass
else: raise RuntimeError('unencrypted')
print('Synthetic PKCS#12 tests passed')
