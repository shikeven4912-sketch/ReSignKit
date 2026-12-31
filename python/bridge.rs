use super::*;
use std::{io::{BufRead,BufReader},process::Stdio};
pub async fn call(req:&J,bid:&str,deploy:Option<(&J,&Option<Installed>)>)->Result<J,Report>{
    let dir=env::current_exe()?.parent().unwrap().join("../Resources");
    let mut hosts=hints(req);
    if hosts.is_empty(){hosts=wifi::hosts().await.into_iter().collect();}
    let msg=json!({"device":req["device"],"bid":bid,"hosts":hosts,"op":if deploy.is_some(){"deploy"}else{"snapshot"},"before":deploy.map(|x|x.1)});
    let mut p=Command::new(dir.join("python/bin/python3.12")).args(["-I","-B"]).arg(dir.join("transport.py")).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    let mut input=p.stdin.take().unwrap();
    writeln!(input,"{msg}")?;
    let mut data=J::Null;
    let mut committed=false;
    for line in BufReader::new(p.stdout.take().unwrap()).lines(){
        let l=line?;
        if let Some(s)=l.strip_prefix("STAGE "){step(s)}
        else if let Some(s)=l.strip_prefix("DATA "){data=serde_json::from_str(s)?;}
        else if l=="READY" && !committed {
            let (result,_)=deploy.ok_or_else(||report!("unexpected write"))?;
            evidence::checkpoint(result)?;
            committed=true;
            writeln!(input,"COMMIT")?;
        }
    }
    if !p.wait()?.success() {
        if committed {step("reconcile")} else {bail!("python transport")}
    }
    if deploy.is_some() && !committed {bail!("no submit")}
    Ok(data)
}
pub async fn read(req:&J,bid:&str)->Result<(Option<Installed>,Vec<Vec<u8>>,String,String),Report>{
    let v=call(req,bid,None).await?;
    let raw=P::from_file("profiles.plist")?;
    let profiles=raw.as_array().ok_or_else(||report!("profiles"))?.iter().filter_map(|v|v.as_data().map(|b|b.to_vec())).collect();
    Ok((serde_json::from_value(v["app"].clone())?,profiles,v["host"].as_str().unwrap_or("").into(),v["name"].as_str().unwrap_or("iPad").into()))
}
