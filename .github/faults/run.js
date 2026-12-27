const fs=require('fs'),cp=require('child_process');const f='src/assistant/net/curl.rs';
const F=[
['no env_remove','            command.env_remove(name);\n','            let _ = name;\n'],
['kill only the child','                unsafe { libc::kill(-(self.child.id() as libc::pid_t), libc::SIGKILL) };\n',''],
['no kill, no reap','if !self.ended {','if false {'],
['no reap','                let _ = self.child.wait();\n',''],
['no process group','.process_group(0)',''],
['no -q','command.args(["-q", "-K"])','command.args(["-K"])'],
['noproxy gone','set("noproxy", "*");','let _ = loopback;'],
['upload not compared','said.status < 400 && ','false && '],
['descriptor stays closed','libc::fcntl(fd, libc::F_SETFD, 0)','libc::fcntl(fd, libc::F_GETFD, 0)'],
['config pipe not closed before the body','            drop(writer);\n            if sent.is_ok() {\n                let _ = input.write_all(&body);\n            }','            if sent.is_ok() {\n                let _ = input.write_all(&body);\n            }\n            drop(input);std::thread::sleep(Duration::from_secs(3600));drop(writer);'],
['reader kept by the parent','        drop(reader);\n','        std::mem::forget(reader);\n'],
['relative PATH','.filter(|dir| dir.is_absolute())',''],
['no execute bit','&& m.permissions().mode() & 0o111 != 0',''],
['status 0 taken','if said.status < 100 {','if false {'],
['stderr cut short','1024 * 1024;','100;'],
['config in the environment','        let mut run = Running {','        command.env("CONFIG_X", &config);\n        let mut run = Running {'],
['body as an argument','        let mut run = Running {','        command.arg("--url-query").arg(String::from_utf8_lossy(&r.body).replace(\'\\0\', ""));\n        let mut run = Running {'],
['wait without a look at the clock','                watch.check()?;\n                thread::sleep','                let _ = watch;\n                thread::sleep'],
['insecure','"globoff", "path-as-is"]','"globoff", "path-as-is", "insecure"]'],
['no connection limit','    set("connect-timeout", &seconds(connect).to_string());\n','    let _ = connect;\n'],
['exit code ignored','if !exit.success() {','if false && !exit.success() {'],
['body sent before the config pipe is read (config by stdin again)','        command.args(["-q", "-K"]).arg(OsString::from(format!("/dev/fd/{fd}")));','        command.args(["-q", "-K"]).arg(OsString::from(format!("/dev/fd/{}", fd + 700)));'],
];
let n=0;for(const[name,a,b]of F){n++;const s=fs.readFileSync(f,'utf8');if(s.split(a).length!==2){console.log('FAULT',n,name,'NOMATCH');continue}
fs.writeFileSync(f,s.split(a).join(b));const o=cp.spawnSync('cargo',['test','--locked','--lib','--','assistant::net'],{encoding:'utf8',timeout:480000,maxBuffer:1<<28});fs.writeFileSync(f,s);
const t=(o.stdout||'')+(o.stderr||'');const fl=[...new Set([...t.matchAll(/^test (\S+) \.\.\. FAILED/gm)].map(m=>m[1].split('::').pop()))];
console.log('FAULT',n,name,'=>',fl.length?'CAUGHT '+fl.slice(0,6).join(','):/could not compile/.test(t)?'NOCOMPILE '+(t.match(/^error.*/m)||'')[0]:o.error||o.status?'CAUGHT (no end) '+o.status+' '+o.signal:'MISSED');}
