"""Private child process. Input and output use anonymous pipes only."""
import sys, json, datetime
from cryptography import x509
from cryptography.hazmat.primitives import serialization as ser
from cryptography.hazmat.primitives.asymmetric import rsa
from cryptography.hazmat.primitives.serialization import pkcs12

def convert(mode, password, source, allowed):
    if not password or b'\0' in password or len(password)>512: raise ValueError()
    if mode=="export":
        if len(password.decode())<12 or len(allowed)!=1: raise ValueError()
        key=ser.load_der_private_key(source,None)
        cert=x509.load_der_x509_certificate(allowed[0])
    elif mode=="import":
        key,cert,_=pkcs12.load_key_and_certificates(source,password)
    else: raise ValueError()
    if not isinstance(key,rsa.RSAPrivateKey) or key.key_size<2048 or cert is None: raise ValueError()
    if cert.public_bytes(ser.Encoding.DER) not in allowed: raise LookupError()
    if not cert.not_valid_before_utc<=datetime.datetime.now(datetime.timezone.utc)<cert.not_valid_after_utc: raise LookupError()
    if key.public_key()!=cert.public_key(): raise LookupError()
    if mode=="import":
        return key.private_bytes(ser.Encoding.DER,ser.PrivateFormat.PKCS8,ser.NoEncryption())
    archive=pkcs12.serialize_key_and_certificates(b"ReSignKit",key,cert,None,ser.BestAvailableEncryption(password))
    if convert("import",password,archive,allowed)!=key.private_bytes(ser.Encoding.DER,ser.PrivateFormat.PKCS8,ser.NoEncryption()): raise ValueError()
    return archive

if __name__=="__main__":
    try:
        mode=sys.argv[1]
        pw=sys.stdin.buffer.readline().removesuffix(b'\n')
        allowed=[bytes.fromhex(c) for c in json.loads(sys.stdin.buffer.readline())]
        sys.stdout.buffer.write(convert(mode,pw,sys.stdin.buffer.read(),allowed))
    except LookupError: sys.exit(12)
    except Exception: sys.exit(13)
