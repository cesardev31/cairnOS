//! Read-only Linux resource evidence. No command lines, titles or environment values.
use std::{collections::BTreeMap, fs, io::Write, path::Path, time::{Duration, Instant}};
use serde_json::{json, Value};
fn read(p: impl AsRef<Path>) -> String { fs::read_to_string(p).unwrap_or_default() }
fn group(name: &str, uid: u64, parent: u64) -> Option<&'static str> {
    if matches!(name,"cairn-compositor"|"cairn-shell"|"cairn-session"|"cairn-greeter"|"cairn-login"|"xdg-desktop-portal-cairn") {return Some("desktop")}
    if matches!(name,"cairn-notes"|"cairn-files"|"cairn-monitor"|"cairn-settings"|"cairn-store"|"cairn-terminal"|"cairn-calculator"|"cairn-games"|"cairn-onboarding") {return Some("own_apps")}
    if name=="cairn-resource-sample" {return Some("measurement")}
    if name.starts_with("cairn-") || matches!(name,"init"|"pipewire"|"pipewire-pulse"|"wireplumber"|"dbus-daemon"|"dhcpcd"|"wpa_supplicant"|"udevd"|"systemd-udevd"|"seatd"|"bluetoothd"|"xdg-desktop-portal"|"xdg-document-portal"|"xdg-permission-store") {return Some("services")}
    if uid==0 && parent==1 {return Some("other_root_children")}
    None
}
fn main() {
    let a:Vec<_>=std::env::args().collect();
    let out=Path::new(&a[1]); let ticks:f64=a[2].parse().unwrap(); let page:u64=a[3].parse().unwrap();
    assert!(read("/etc/os-release").lines().any(|s|s=="ID=cairnos"), "Must run on CairnOS");
    fs::create_dir_all(out).unwrap();
    let mut log=fs::File::create(out.join("samples.jsonl")).unwrap();
    let start=Instant::now(); let mut prior=BTreeMap::new(); let mut samples=Vec::new();
    for index in 0..13 {
        if index>0 {std::thread::sleep(Duration::from_secs(index*5).saturating_sub(start.elapsed()));}
        let at=start.elapsed().as_secs_f64();let mut processes=Vec::new();
        for entry in fs::read_dir("/proc").unwrap().flatten() {
            let Ok(pid)=entry.file_name().to_string_lossy().parse::<u64>() else {continue};
            let dir=entry.path();let stat=read(dir.join("stat"));let Some(end)=stat.rfind(')') else {continue};
            let fields:Vec<_>=stat[end+1..].split_whitespace().collect();if fields.len()<22 {continue}
            let n=|i:usize| fields[i].parse::<u64>().unwrap_or(0);
            let parent=n(1);let identity=(pid,n(19));let cpu=n(11)+n(12);
            let status=read(dir.join("status"));let uid=status.lines().find(|s|s.starts_with("Uid:")).and_then(|s|s.split_whitespace().nth(1)).and_then(|s|s.parse().ok()).unwrap_or(u64::MAX);
            let exe=fs::read_link(dir.join("exe")).ok();
            let name=exe.as_ref().and_then(|p|p.file_name()).map(|s|s.to_string_lossy().trim_end_matches(" (deleted)").to_owned()).unwrap_or_else(||read(dir.join("comm")).trim().to_owned());
            let Some(category)=group(&name,uid,parent) else {continue};
            // RSS is in pages; PSS is kB in smaps_rollup. Missing PSS is never zero.
            let rss=fields[21].parse::<u64>().unwrap_or(0)*page/1024;
            let smaps=read(dir.join("smaps_rollup"));
            let pss=smaps.lines().find(|s|s.starts_with("Pss:")).and_then(|s|s.split_whitespace().nth(1)).and_then(|s|s.parse::<u64>().ok());
            let percent=prior.get(&identity).and_then(|(old,when):&(u64,f64)| (at>*when).then(||100.*cpu.saturating_sub(*old) as f64/ticks/(at-*when)));
            prior.insert(identity,(cpu,at));
            processes.push(json!({"pid":pid,"start_ticks":identity.1,"parent":parent,"uid":uid,"name":name,"group":category,"cpu_ticks":cpu,"cpu_percent_one_core":percent,"rss_kib":rss,"pss_kib":pss}));
        }
        let sample=json!({"elapsed_s":at,"uptime":read("/proc/uptime").split_whitespace().next(),"host_cpu_stat":read("/proc/stat").lines().next(),"meminfo":read("/proc/meminfo"),"processes":processes});
        writeln!(log,"{sample}").unwrap();log.flush().unwrap();samples.push(sample);
    }
    let mut per_process:BTreeMap<(u64,u64),Vec<Value>>=BTreeMap::new();
    let mut groups:BTreeMap<String,Vec<Value>>=BTreeMap::new();
    for sample in &samples {
        let mut totals:BTreeMap<String,(u64,u64,u64,u64,f64)>=BTreeMap::new();
        for p in sample["processes"].as_array().unwrap() {
            per_process.entry((p["pid"].as_u64().unwrap(),p["start_ticks"].as_u64().unwrap())).or_default().push(p.clone());
            let v=totals.entry(p["group"].as_str().unwrap().to_owned()).or_default();
            v.0+=p["rss_kib"].as_u64().unwrap();v.2+=1;
            if let Some(pss)=p["pss_kib"].as_u64(){v.1+=pss;v.3+=1}
            v.4+=p["cpu_percent_one_core"].as_f64().unwrap_or(0.);
        }
        for (name,(rss,pss,count,covered,cpu)) in totals {
            groups.entry(name).or_default().push(json!({"rss_kib":rss,"pss_known_kib":pss,"process_count":count,"pss_covered":covered,"cpu_percent_one_core":if sample["elapsed_s"].as_f64().unwrap()>1. {Some(cpu)} else {None}}));
        }
    }
    fn stats(rows:&[Value],key:&str)->Value {
        let values:Vec<f64>=rows.iter().filter_map(|v|v[key].as_f64()).collect();
        if values.is_empty(){return Value::Null}
        json!({"samples":values.len(),"mean":values.iter().sum::<f64>()/values.len() as f64,"max":values.iter().copied().fold(0.,f64::max)})
    }
    let process_summary:Vec<_>=per_process.values().map(|rows|json!({"pid":rows[0]["pid"],"name":rows[0]["name"],"group":rows[0]["group"],"rss_kib":stats(rows,"rss_kib"),"pss_kib":stats(rows,"pss_kib"),"cpu_percent_one_core":stats(rows,"cpu_percent_one_core")})).collect();
    let group_summary:Vec<_>=groups.iter().map(|(name,rows)|json!({"group":name,"rss_kib":stats(rows,"rss_kib"),"pss_known_kib":stats(rows,"pss_known_kib"),"pss_complete_all_samples":rows.iter().all(|r|r["process_count"]==r["pss_covered"]),"cpu_percent_one_core":stats(rows,"cpu_percent_one_core")})).collect();
    let report=json!({"duration_s":start.elapsed().as_secs_f64(),"sample_count":samples.len(),"interval_s":5,"clock_ticks":ticks,"page_bytes":page,"host_pid1":read("/proc/1/comm").trim(),"pid1_visible":!read("/proc/1/comm").is_empty(),"pid_namespace":fs::read_link("/proc/self/ns/pid").ok().map(|p|p.to_string_lossy().into_owned()),"kernel":read("/proc/sys/kernel/osrelease").trim(),"os_release":read("/etc/os-release"),"logical_cpus":read("/proc/stat").lines().filter(|s|s.starts_with("cpu") && s.as_bytes().get(3).is_some_and(u8::is_ascii_digit)).count(),"groups":group_summary,"processes":process_summary,"limits":["Current uncontrolled session; agent and other applications active. No settings changed.","CPU 100% means one fully occupied logical CPU. First sample is a baseline.","RSS includes shared pages and must not be interpreted as exclusive physical memory.","Missing PSS indicates insufficient access or a process exiting; known PSS sums may be incomplete.","Processes are selected by executable name; unknown root children of init are listed separately.","Exited or short-lived processes between snapshots may be missed. GPU memory and kernel allocations are not attributed.","No equivalent GNOME or KDE measurement was performed."]});
    fs::write(out.join("results.json"),serde_json::to_string_pretty(&report).unwrap()+"\n").unwrap();
    println!("{}",serde_json::to_string_pretty(&report["groups"]).unwrap());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn user_apps_and_measuring_process_are_not_counted_as_services() {
        assert_eq!(group("cairn-shell",1000,1),Some("desktop"));
        assert_eq!(group("cairn-monitor",1000,1),Some("own_apps"));
        assert_eq!(group("cairn-resource-sample",0,1),Some("measurement"));
        assert_eq!(group("init",0,0),Some("services"));
        assert_eq!(group("unidentified-daemon",0,1),Some("other_root_children"));
        assert_eq!(group("brave",1000,1),None);
    }
}
