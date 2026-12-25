#![allow(dead_code)]
mod folder_view;
mod reveal;
use std::time::Instant;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::SHOpenFolderAndSelectItems;

fn call(file: std::path::PathBuf) {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let t = Instant::now();
        let r = folder_view::Pidl::of(&file).and_then(|p| SHOpenFolderAndSelectItems(p.0, None, 0));
        println!("CALL {:?} -> {r:?} in {:?}", file.file_name().unwrap(), t.elapsed());
        CoUninitialize();
    }).join().unwrap();
}
fn dump(dir: &std::path::Path, secs: u32) {
    let script = r#"
$sw=[Diagnostics.Stopwatch]::StartNew()
foreach($i in 0..[int]$env:SECS){
 $l=@((New-Object -ComObject Shell.Application).Windows() | % { "hwnd=$($_.HWND) busy=$($_.Busy) state=$($_.ReadyState) path=$(Split-Path $_.Document.Folder.Self.Path -Leaf) items=$($_.Document.Folder.Items().Count) focus=$($_.Document.FocusedItem.Name) sel=[$(@($_.Document.SelectedItems()|% Name) -join ',')]" })
 "  t=$($sw.ElapsedMilliseconds) n=$($l.Count) $($l -join ' | ')"
 Start-Sleep -Milliseconds 1500
}
"  explorer: " + ((Get-Process explorer -ErrorAction SilentlyContinue | % { "$($_.Id) start=$($_.StartTime.ToString('HH:mm:ss')) title=$($_.MainWindowTitle)" }) -join ' | ') + " now=" + (Get-Date).ToString('HH:mm:ss')
"#;
    let o = std::process::Command::new("powershell").args(["-NoProfile", "-Command", script]).env("SECS", (secs * 2 / 3).to_string()).env("D", dir).output().unwrap();
    print!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
}
fn main() {
    if std::env::args().nth(1).as_deref() == Some("load") {
        for _ in 0..std::thread::available_parallelism().unwrap().get() { std::thread::spawn(|| loop { std::hint::spin_loop() }); }
    }
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join("2023-05 Città, à mare");
    std::fs::create_dir(&dir).unwrap();
    for i in 1..=60 { std::fs::write(dir.join(format!("IMG_{i}.jpg")), "x").unwrap(); }
    dump(&dir, 0);
    call(dir.join("IMG_50.jpg"));
    dump(&dir, 18);
    call(dir.join("IMG_7.jpg"));
    dump(&dir, 6);
    let dir2 = d.path().join("seconda");
    std::fs::create_dir(&dir2).unwrap();
    for i in 1..=60 { std::fs::write(dir2.join(format!("IMG_{i}.jpg")), "x").unwrap(); }
    call(dir2.join("IMG_50.jpg"));
    dump(&dir2, 6);
}
