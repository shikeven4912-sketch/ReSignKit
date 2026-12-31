use super::*;
use isideload::util::storage::SideloadingStorage;
use std::{os::unix::fs::OpenOptionsExt,process::Stdio,fs::OpenOptions};
pub fn transfer(export:bool, req:&J,email:&str, allowed:Vec<String>, pw:&str)->Result<J,Report>{
    if allowed.is_empty(){step("p12_mismatch");bail!("not eligible")}
    let path=Path::new(req["archivePath"].as_str().unwrap_or(""));
    if !path.is_absolute() || !path.extension().is_some_and(|x| x.eq_ignore_ascii_case("p12")) {step("p12_file");bail!("path")}
    let slot=format!("{}/key",hex::encode(Sha256::digest(email.as_bytes())));
    let storage=KeyringStorage::new(SERVICE.into());
    step("p12_key");
    let existing=storage.retrieve_data(&slot)?.map(Zeroizing::new);
    let source=if export {
        existing.as_ref().ok_or_else(||report!("missing local key"))?.clone()
    }else{
        step("p12_file");
        let m=std::fs::symlink_metadata(path)?;
        if !m.is_file() || m.len()>2_000_000 {bail!("file")}
        Zeroizing::new(std::fs::read(path)?)
    };
    step("p12_password");
    if pw.contains(['\r','\n','\0']) || pw.is_empty() || pw.len()>512 {bail!("invalid input")}
    let dir=env::current_exe()?.parent().unwrap().join("../Resources");
    let mut child=Command::new(dir.join("python/bin/python3.12"))
        .args(["-I","-B"]).arg(dir.join("identity.py")).arg(if export {"export"}else{"import"})
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    {
        let mut pipe=child.stdin.take().unwrap();
        writeln!(pipe,"{pw}")?;
        writeln!(pipe,"{}",serde_json::to_string(&allowed)?)?;
        pipe.write_all(&source)?;
    }
    let result=child.wait_with_output()?;
    let bytes=Zeroizing::new(result.stdout);
    if !result.status.success() || bytes.is_empty(){
        if result.status.code()==Some(12){step("p12_mismatch");}
        bail!("conversion")
    }
    if export{
        step("p12_file");
        let mut file=OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        return Ok(json!({"exported":true}));
    }
    step("p12_key");
    if let Some(old)=storage.retrieve_data(&slot)?.map(Zeroizing::new){
        if old.as_slice()!=bytes.as_slice(){step("p12_conflict");bail!("conflict")}
        return Ok(json!({"unchanged":true}));
    }
    storage.store_data(&slot,&bytes)?;
    let readback=storage.retrieve_data(&slot)?.map(Zeroizing::new);
    if readback.as_deref()!=Some(&*bytes){bail!("readback")}
    Ok(json!({"imported":true}))
}
