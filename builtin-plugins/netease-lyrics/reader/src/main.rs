// External companion. Playback remains a resource of the API-1 plugin.
mod elog;
use serde_json::{json, Value};
use std::{io::{Read,Seek,SeekFrom},path::PathBuf,time::{Duration,SystemTime,UNIX_EPOCH}};
#[link(name="kernel32")]
extern "system" {
    fn GetTickCount64()->u64;
    fn OpenProcess(access:u32,inherit:i32,pid:u32)->isize;
    fn GetExitCodeProcess(handle:isize,code:*mut u32)->i32;
    fn CloseHandle(handle:isize)->i32;
}
fn alive(pid:u32)->bool {
    if pid==0{return false;}
    unsafe {
        let handle=OpenProcess(0x1000,0,pid);
        if handle==0{return false;}
        let mut code=0;
        let active=GetExitCodeProcess(handle,&mut code)!=0&&code==259;
        CloseHandle(handle);active
    }
}
fn main()->Result<(),Box<dyn std::error::Error>> {
    let (mut dir,mut config,mut source,mut parent)=(None,None,None,None);
    let mut args=std::env::args_os().skip(1);
    while let Some(arg)=args.next() {
        let value=args.next().ok_or("missing argument value")?;
        match arg.to_str() {
            Some("--plugin-dir")=>dir=Some(PathBuf::from(value)),
            Some("--config")=>config=Some(PathBuf::from(value)),
            Some("--log")=>source=Some(PathBuf::from(value)),
            Some("--parent")=>parent=Some(value.to_str().ok_or("invalid parent")?.parse::<u32>()?),
            _=>return Err("unknown argument".into()),
        }
    }
    let dir=dir.ok_or("--plugin-dir is required")?;
    std::fs::create_dir_all(&dir)?;
    let source=source.or_else(||std::env::var_os("LOCALAPPDATA").map(|p|PathBuf::from(p).join("NetEase/CloudMusic/cloudmusic.elog"))).ok_or("--log is required")?;
    let path=dir.join("playback.js");
    let mut log=elog::Log::default();
    let mut offset=0;
    let mut enabled=config.is_none();
    let mut next_config=std::time::Instant::now()-Duration::from_secs(1);
    loop {
        if parent.is_some_and(|pid|!alive(pid)){break;}
        if next_config.elapsed()>=Duration::from_secs(1) {
            if let Some(ref file)=config {
                if let Ok(c)=std::fs::read(file).and_then(|b|serde_json::from_slice::<Value>(&b).map_err(std::io::Error::other)) {
                    enabled=c["plugins"]["netease-lyrics"]["on"].as_bool().unwrap_or(false);
                }
            }
            next_config=std::time::Instant::now();
        }
        if enabled {
            match std::fs::File::open(&source) {
                Ok(mut file)=>{
                    if file.metadata().is_ok_and(|m|m.len()<offset){offset=0;log=elog::Log::default();}
                    if file.seek(SeekFrom::Start(offset)).is_ok(){
                        let mut added=Vec::new();
                        if file.read_to_end(&mut added).is_ok(){offset+=added.len()as u64;log.feed(&added);}
                    }
                },
                Err(_)=>{offset=0;log=elog::Log::default();}
            }
        }
        let p=&log.playback;
        let at=SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis()as u64;
        let ticks=unsafe{GetTickCount64()};
        let paused_at=p.paused_at.map(|paused|at.saturating_sub(ticks.saturating_sub(paused)));
        let value=if !enabled||p.song_id.is_empty()||!alive(p.pid){json!({"state":"idle","at":at})}
            else{json!({"state":"ready","source":"cloudmusic.elog","songId":p.song_id,"title":p.title,"artist":p.artist,"album":p.album,"position":p.position(ticks),"duration":p.duration,"playing":p.playing,"pausedAt":paused_at,"rate":1,"at":at})};
        let temp=path.with_extension("tmp");
        std::fs::write(&temp,format!("globalThis.deliverNeteasePlayback({value});\n"))?;
        // A browser may briefly hold the destination open. Retry next tick.
        let _=std::fs::rename(&temp,&path);
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(())
}
