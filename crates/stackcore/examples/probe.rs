//! 冒烟测试：真实机器上跑一遍核心能力，打印结果
use std::time::Instant;

fn main() {
    println!("== 数据目录 ==");
    println!("{}", stackcore::paths::data_dir().display());

    let t0 = Instant::now();
    match stackcore::inventory::list_programs() {
        Ok(list) => {
            println!("== 清单：{} 个程序（{:.2}s）", list.len(), t0.elapsed().as_secs_f32());
            for p in list.iter().take(12) {
                println!(
                    "  {:<35} {:<18} {:<10} prov={:?} loc={}",
                    truncate(&p.name, 35),
                    truncate(&p.version, 18),
                    truncate(&p.publisher, 10),
                    p.provenance,
                    truncate(&p.install_location, 46)
                );
            }
            // 已有目录的程序
            let with_dir = list.iter().filter(|p| !p.install_location.is_empty() && std::path::Path::new(&p.install_location).exists()).count();
            println!("  其中 {} 个有可用的安装目录", with_dir);

            // 挑一个评估迁移
            if let Some(p) = list.iter().find(|p| !p.install_location.is_empty() && std::path::Path::new(&p.install_location).exists()) {
                println!("\n== 迁移评估：{} → D:\\StackDeckMoved ==", p.name);
                match stackcore::migrate::assess(&p.name, r"D:\StackDeckMoved") {
                    Ok(a) => {
                        println!("  可行性: {:?}", a.feasibility);
                        println!("  大小: {}  引用: {} 条", stackcore::util::human_size(a.size), a.references.len());
                        for r in a.blockers.iter() { println!("  阻断: {}", r); }
                        for r in a.reasons.iter() { println!("  提示: {}", r); }
                        for r in a.references.iter().take(6) { println!("  引用: [{}] {} = {}", r.kind, r.location, truncate(&r.value, 60)); }
                    }
                    Err(e) => println!("  评估失败: {}", e),
                }
            }
        }
        Err(e) => println!("清单枚举失败: {}", e),
    }

    println!("\n== 快照 ==");
    let t1 = Instant::now();
    let s = stackcore::snapshot::capture(2);
    println!(
        "  {} 个文件、{} 个注册表键、{} 个服务，耗时 {:.2}s",
        s.files.len(), s.keys.len(), s.services.len(), t1.elapsed().as_secs_f32()
    );

    println!("\n== 状态库 ==");
    let db = stackcore::store::load();
    println!("  历史 {} 条，源 {} 个，仓库 {} 个",
        db.history.len(), db.sources.len(), stackcore::store::index_repo().len());
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_string() }
    else { s.chars().take(n - 1).collect::<String>() + "…" }
}
