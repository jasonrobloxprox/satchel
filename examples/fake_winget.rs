//! Stands in for winget.exe when testing the window: long lists, Chinese output, slow, failing and hanging installers.
use std::io::Write;
use std::time::Duration;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let me = std::env::current_exe().unwrap();
    let log = |what: &str| {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(me.with_file_name("calls.log")).unwrap();
        writeln!(f, "{t}\t{what}\t{}", a.join(" ")).unwrap();
    };
    let nap = |ms| std::thread::sleep(Duration::from_millis(ms));
    let id = a.iter().position(|x| x == "--id").and_then(|i| a.get(i + 1)).cloned().unwrap_or_default();
    match a[0].as_str() {
        "list" => {
            println!("名称{}ID{}版本{}可用{}源", " ".repeat(20), " ".repeat(22), " ".repeat(4), " ".repeat(4));
            println!("{}", "-".repeat(70));
            for i in 0..5000 { println!("应用 {i:<19}Vendor.App{i:<14}1.0     {}winget", if i < 6 { "2.0     " } else { "        " }) }
            println!("6 个升级可用。");
        }
        "search" => {
            println!("名称{}ID{}版本", " ".repeat(20), " ".repeat(22));
            println!("{}", "-".repeat(56));
            for n in ["Ok", "Hash", "Denied", "Hang"] { println!("测试 {n:<19}Test.{n:<19}1.0") }
            for i in 0..40 { println!("测试 Many{i:<15}Test.Many{i:<15}1.0") }
        }
        "show" => println!("已找到 测试 [{id}]\n描述: 一个小应用"),
        _ => {
            log("start");
            println!("已找到 [{id}]\n正在下载 https://example.com/setup.exe");
            for p in 1..=10 { print!("\r  ██████▒▒▒▒  {p}.00 MB / 10.0 MB"); std::io::stdout().flush().unwrap(); nap(60) }
            println!("\n正在安装");
            match id.as_str() {
                "Test.Hang" => { let _ = std::process::Command::new("ping").args(["-n", "60", "127.77.13.11"]).stdout(std::process::Stdio::null()).status(); }
                "Test.Hash" => { println!("安装程序哈希不匹配"); log("end"); std::process::exit(0x8A15_0011u32 as i32) }
                "Test.Denied" => { log("end"); std::process::exit(0x8A15_010Cu32 as i32) }
                _ => nap(150),
            }
            println!("完成");
            log("end");
        }
    }
}
