//! 网页更新源：抓取官网/下载页，正则提取版本与下载链接。
use crate::store::{self, WebSource};
use regex::Regex;

fn agent() -> ureq::Agent {
    let proxy_url = store::load().settings.proxy_url.trim().to_string();
    let mut builder = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(30))).http_status_as_error(false);
    if !proxy_url.is_empty() { if let Ok(proxy) = ureq::Proxy::new(&proxy_url) { builder = builder.proxy(Some(proxy)); } }
    builder.build().into()
}

fn fetch(url: &str) -> Result<String, String> {
    let u = url.trim();
    if !(u.starts_with("https://") || u.starts_with("http://")) { return Err("链接必须以 http:// 或 https:// 开头".into()); }
    let mut resp = agent().get(u).header("User-Agent", concat!("StackDeck/", env!("CARGO_PKG_VERSION"))).call().map_err(|e| format!("网页请求失败：{e}"))?;
    if !resp.status().is_success() { return Err(format!("网页返回 HTTP {}", resp.status().as_u16())); }
    let ct = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
    // 二进制安装包不是网页：交给直链逻辑处理，不能按 UTF-8 读整个响应体。
    if ct.contains("octet-stream") || ct.contains("application/x-ms") || ct.contains("exe") || ct.contains("zip") || ct.contains("application/x-7z") {
        return Ok(String::new());
    }
    let mut buf = Vec::new();
    use std::io::Read;
    resp.body_mut().as_reader().take(8 * 1024 * 1024).read_to_end(&mut buf).map_err(|e| format!("读取网页失败：{e}"))?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn url_installer_name(url: &str) -> Option<String> {
    let clean = url.split(['?', '#']).next().unwrap_or(url);
    let name = clean.rsplit('/').next().unwrap_or("").to_string();
    let lower = name.to_lowercase();
    if lower.ends_with(".exe") || lower.ends_with(".msi") { Some(name) } else { None }
}

fn resolve(base: &str, link: &str) -> String {
    let l = link.trim().trim_matches('"').trim_matches('\'');
    if l.starts_with("http://") || l.starts_with("https://") { return l.to_string(); }
    if l.starts_with("//") { return format!("https:{}", l); }
    let scheme_end = base.find("://").map(|i| i + 3).unwrap_or(0);
    let host_end = base[scheme_end..].find('/').map(|i| scheme_end + i).unwrap_or(base.len());
    let origin = &base[..host_end];
    if l.starts_with('/') { return format!("{}{}", origin, l); }
    let base_clean = base.split(['?', '#']).next().unwrap_or(base);
    let dir = match base_clean.rfind('/') { Some(i) if i >= scheme_end => &base[..i + 1], _ => "" };
    if dir.is_empty() { format!("{}/{}", origin, l.trim_start_matches('/')) } else { format!("{}{}", dir, l) }
}

/// 页面是 www.<host> 时，页面里解析出的同站下载链接若丢了 www 前缀（证书只覆盖 www），补回 www 主机，避免 TLS 主机名不匹配。
fn prefer_www_host(page_url: &str, download_url: &str) -> String {
    let host_of = |u: &str| u.split("://").nth(1).and_then(|r| r.split('/').next()).unwrap_or("").to_lowercase();
    let ph = host_of(page_url); let dh = host_of(download_url);
    if !ph.starts_with("www.") || dh.is_empty() || ph[4..] != dh { return download_url.to_string(); }
    if let Some(pos) = download_url.find("://") {
        let after = &download_url[pos + 3..];
        if after.to_lowercase().starts_with(&dh) { return format!("{}://{}{}", &download_url[..pos], ph, &after[dh.len()..]); }
    }
    download_url.to_string()
}

fn base_program_name(name: &str) -> String {
    let lower = name.trim().to_lowercase();
    let head = lower.split("版本").next().unwrap_or("").trim().to_string();
    head.split_whitespace().filter(|tok| !tok.chars().any(|c| c.is_ascii_digit())).collect::<Vec<_>>().join(" ").chars().filter(|c| c.is_alphanumeric() || *c == ' ').collect::<String>().trim().to_string()
}

fn refresh_local(src: &WebSource, programs: &[crate::model::Program]) -> String {
    if !src.bound_program_id.trim().is_empty() {
        if let Some(p) = programs.iter().find(|p| p.id == src.bound_program_id) { return p.version.trim().to_string(); }
    }
    let target = base_program_name(if src.program.trim().is_empty() { &src.name } else { &src.program });
    if !target.is_empty() { if let Some(p) = programs.iter().find(|p| base_program_name(&p.name) == target && !p.version.trim().is_empty()) { return p.version.trim().to_string(); } }
    src.local_version.clone()
}

fn auto_version(html: &str) -> String {
    // 去掉脚本、样式和嵌入的 JSON 数据块，避免把 p2p-xy-sdk.2.1.12.1.min.js 这类资源版本当成软件版本。
    let mut cleaned = html.to_string();
    for pat in [r"(?is)<script\b[^>]*>.*?</script>", r"(?is)<style\b[^>]*>.*?</style>", r"(?is)<textarea\b[^>]*>.*?</textarea>"] {
        if let Ok(re) = Regex::new(pat) { cleaned = re.replace_all(&cleaned, " ").into_owned(); }
    }
    let patterns = [
        r"(?i)(?:version|版本|ver\.?)\s*[:：]?\s*v?(\d+(?:\.\d+){1,3}(?:[-+][0-9A-Za-z._-]+)?)",
        r"(?i)\bv?(\d+\.\d+(?:\.\d+){0,3}(?:[-+][0-9A-Za-z._-]+)?)\b",
    ];
    for (pi, pat) in patterns.iter().enumerate() {
        if let Ok(re) = Regex::new(pat) {
            for c in re.captures_iter(&cleaned) {
                let Some(m) = c.get(1).or_else(|| c.get(0)) else { continue };
                let after = &cleaned[m.end()..];
                let after_l = after.trim_start().to_lowercase();
                if after_l.starts_with(".js") || after_l.starts_with(".css") || after_l.starts_with(".min.js") || after_l.starts_with(".png") || after_l.starts_with(".svg") { continue; }
                let before = &cleaned[..m.start()];
                if before.ends_with('.') || before.ends_with('/') || before.ends_with('-') || before.ends_with('_') { continue; }
                // 通用数字模式跳过 HTML 属性值/资源参数（如 height="120.407"）；带 version 关键字的模式不受影响
                if pi == 1 { let gt = before.rfind('>').map(|i| i + 1).unwrap_or(0); let lt = before.rfind('<').unwrap_or(0); if lt > gt { continue; } let bc = before.chars().last(); let ac = after.chars().next(); if matches!(bc, Some('"') | Some('\'') | Some('=') | Some(':')) || matches!(ac, Some('"') | Some('\'') | Some('/')) { continue; } }
                let v = m.as_str().trim().trim_start_matches(['v', 'V']).to_string();
                if !v.is_empty() { return v; }
            }
        }
    }
    String::new()
}

fn auto_download_candidates(html: &str, page_url: &str) -> Vec<String> {
    let pats = [r#"(?i)href\s*=\s*["']([^"']+\.(?:exe|msi)(?:\?[^"']*)?)["']"#, r#"(?i)href\s*=\s*["']([^"']*(?:download|setup|installer)[^"']*)["']"#];
    let mut out: Vec<String> = Vec::new();
    for pat in pats {
        if let Ok(re) = Regex::new(pat) {
            for c in re.captures_iter(html) {
                if let Some(m) = c.get(1) {
                    let u = resolve(page_url, m.as_str());
                    let ul = u.to_lowercase();
                    let asset_ext = [".svg", ".png", ".jpg", ".jpeg", ".webp", ".ico", ".css", ".js", ".mp4", ".woff", ".woff2"].iter().any(|e| ul.ends_with(e));
                    if u.starts_with("http") && !u.contains("#/") && !ul.contains("javascript:") && !asset_ext && !out.contains(&u) { out.push(u); }
                }
            }
        }
    }
    // 优先 exe/msi 直链，其次带 latest 的稳定下载入口（如 /download/pc/latest）。
    out.sort_by_key(|u| { let l = u.to_lowercase(); if l.contains(".exe") || l.contains(".msi") { 0 } else if l.contains("latest") { 1 } else { 2 } });
    out
}

fn auto_download(html: &str, page_url: &str) -> String {
    auto_download_candidates(html, page_url).into_iter().next().unwrap_or_default()
}

fn header_filename(cd: &str) -> String {
    for part in cd.split(';') {
        let p = part.trim();
        if let Some(rest) = p.strip_prefix("filename=").or_else(|| p.strip_prefix("filename*=")) {
            let val = rest.trim().trim_matches('"');
            let val = val.rsplit("''").next().unwrap_or(val);
            return val.rsplit(['/', '\\']).next().unwrap_or(val).to_string();
        }
    }
    String::new()
}

#[optimize(speed)]
fn version_from_filename(name: &str) -> String {
    let base = Regex::new(r"(\d+\.\d+(?:\.\d+){0,3})").ok().and_then(|re| re.captures(name)).and_then(|c| c.get(1)).map(|m| m.as_str().to_string()).unwrap_or_default();
    if base.is_empty() { return String::new(); }
    let idx = name.find(&base).unwrap_or(0) + base.len();
    let rest = &name[idx..];
    if let Ok(re) = Regex::new(r"[-_](\d{3,}(?:\.\d+){1,3})") {
        if let Some(m) = re.captures(rest).and_then(|c| c.get(1)) { return format!("{}.{}", base, m.as_str()); }
    }
    base
}

/// HEAD 探测直接下载链接：如果是 exe/msi 或响应头给出 attachment 文件名，则返回真实文件名。
fn head_installer_filename(url: &str) -> Option<String> {
    let u = url.trim();
    if !(u.starts_with("https://") || u.starts_with("http://")) { return None; }
    let resp = agent().head(u).header("User-Agent", concat!("StackDeck/", env!("CARGO_PKG_VERSION"))).call().ok()?;
    if !resp.status().is_success() { return None; }
    let h = resp.headers();
    let ct = h.get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
    let cd = h.get("content-disposition").and_then(|v| v.to_str().ok()).unwrap_or("");
    let mut name = header_filename(cd);
    if name.is_empty() { name = u.split(['?', '#']).next().unwrap_or(u).rsplit('/').next().unwrap_or("").to_string(); }
    let lower = name.to_lowercase();
    let direct = lower.ends_with(".exe") || lower.ends_with(".msi") || (!cd.is_empty() && (ct.contains("octet-stream") || ct.contains("application/x-ms") || ct.contains("exe")));
    if direct && (lower.ends_with(".exe") || lower.ends_with(".msi") || name.contains('.')) { Some(name) } else { None }
}


fn fetch_text_with_referer(url: &str, referer: &str) -> Result<String, String> {
    let u = url.trim();
    if !(u.starts_with("https://") || u.starts_with("http://")) { return Err("invalid url".into()); }
    let mut resp = agent().get(u).header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36").header("Referer", referer).call().map_err(|e| e.to_string())?;
    if !resp.status().is_success() { return Err(format!("HTTP {}", resp.status().as_u16())); }
    let mut buf = Vec::new(); use std::io::Read;
    resp.body_mut().as_reader().take(4 * 1024 * 1024).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn collect_json_strings(v: &serde_json::Value, path: &str, out: &mut Vec<(String, String)>) {
    match v {
        serde_json::Value::Object(map) => for (k, val) in map {
            let np = if path.is_empty() { k.clone() } else { format!("{}.{}", path, k) };
            if let Some(s) = val.as_str() { out.push((np.to_lowercase(), s.to_string())); }
            else { collect_json_strings(val, &np, out); }
        },
        serde_json::Value::Array(arr) => for val in arr { collect_json_strings(val, path, out); },
        _ => {}
    }
}

fn origin_of(url: &str) -> String {
    if let Some(p) = url.find("://") {
        let s = p + 3; let rest = &url[s..];
        let end = rest.find('/').map(|i| s + i).unwrap_or(url.len());
        return url[..end].to_string();
    }
    String::new()
}

/// 从配置 JSON 里选 Windows 安装包：优先官方顶层字段（winInstallerUrl 等），避免误选 packages/backup_packages 里的其他通道或架构版本。
fn pick_installer_from_json(v: &serde_json::Value) -> Option<(String, String)> {
    let mut strs = Vec::new(); collect_json_strings(v, "", &mut strs);
    let official_keys = ["wininstallerurl", "wininstaller", "windowsinstallerurl", "windowsdownloadurl", "pcinstallerurl", "downloadurl"];
    let mut best: Option<(i32, String)> = None;
    for (path, s) in &strs {
        let l = s.to_lowercase();
        if !(l.starts_with("http://") || l.starts_with("https://")) { continue; }
        if l.contains(".dmg") || l.contains(".apk") || l.contains(".zip") || l.contains("mac") { continue; }
        let last = path.rsplit('.').next().unwrap_or(path);
        let depth = path.split('.').count();
        let mut score = if l.contains(".exe") || l.contains(".msi") { 100 } else if l.contains("download") || l.contains("installer") { 5 } else { continue; };
        if official_keys.contains(&last) { score += 150; }
        if depth <= 2 { score += 80; }
        if path.contains("win") || l.contains("win") { score += 40; }
        if path.contains("installer") { score += 20; }
        if path.contains("download") { score += 10; }
        if path.contains("origin") { score -= 20; }
        if path.contains("package") || path.contains("backup") || path.contains("parallel") || path.contains("preinstall") { score -= 50; }
        if path.contains("genflow") || path.contains("kuku") || path.contains("tv") || path.contains("android") || path.contains("iphone") || path.contains("ipad") || path.contains("linux") || path.contains("harmony") { score -= 300; }
        if l.contains("kuku") || l.contains("genflow") { score -= 300; }
        if path.contains("guanjia") { score += 500; }
        if best.as_ref().map(|(bs, _)| score > *bs).unwrap_or(true) { best = Some((score, s.clone())); }
    }
    let url = best?.1;
    let clean = url.split(['?', '#']).next().unwrap_or(&url);
    let mut ver = version_from_filename(clean.rsplit('/').next().unwrap_or(clean));
    if ver.is_empty() {
        for (path, s) in &strs {
            let kl = path.to_lowercase();
            if kl.contains("version") && !kl.contains("fe") && !kl.contains("mac") && !kl.contains("tv") && !kl.contains("origin") && !kl.contains("need") && !kl.contains("min") {
                let val = s.trim().trim_start_matches(['v', 'V']);
                if val.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) && val.chars().all(|c| c.is_ascii_digit() || c == '.' || c == '-') { ver = val.to_string(); break; }
            }
        }
    }
    Some((url, ver))
}

/// JS SPA 发布页（如夸克网盘）：页面本身没有静态版本号和直链，需要从页面/脚本里找版本配置 API，解析返回 JSON 里的 Windows 安装包链接。
fn discover_spa_download(html: &str, page_url: &str) -> Option<(String, String, String)> {
    let origin = origin_of(page_url); if origin.is_empty() { return None; }
    let mut texts: Vec<String> = vec![html.to_string()];
    if let Ok(re) = Regex::new(r#"(?is)<script[^>]+src=(?:"([^"]+)"|'([^']+)'|([^\s>]+))"#) {
        let urls: Vec<String> = re.captures_iter(html).take(30).filter_map(|c| c.get(1).or_else(|| c.get(2)).or_else(|| c.get(3)).map(|m| resolve(page_url, m.as_str().trim()))).filter(|u| u.starts_with("http")).collect();
        // 分 8 个一批并行抓取脚本 chunk，避免 Next.js 等页面 20+ 个 chunk 串行等待。
        for batch in urls.chunks(8) {
            let fetched: Vec<String> = std::thread::scope(|scope| {
                let handles: Vec<_> = batch.iter().map(|u| scope.spawn(move || fetch_text_with_referer(u, page_url).ok())).collect();
                handles.into_iter().filter_map(|h| h.join().ok().flatten()).collect()
            });
            texts.extend(fetched);
        }
    }
    // 脚本里直接写死的安装包 URL（例如百度网盘 semdownload 的渠道包）：收集所有 exe/msi，选版本号最高的一个（同版本优先官网默认渠道）。
    let mut best_exe: Option<(String, String, String)> = None;
    let mut stable_exe: Option<String> = None;
    if let Ok(re) = Regex::new(r#"https?://[A-Za-z0-9._~:/?#@!$&'()*+,;=%-]+\.(?:exe|msi)"#) {
        for t in &texts {
            for m in re.find_iter(t) {
                let url = m.as_str().to_string(); let l = url.to_lowercase();
                if l.contains("mac") || l.contains(".dmg") || l.contains(".apk") || l.contains(".zip") { continue; }
                let name = url.split(['?', '#']).next().unwrap_or(&url).rsplit('/').next().unwrap_or("update.exe").to_string();
                let ver = version_from_filename(&name); if ver.is_empty() { if stable_exe.is_none() { stable_exe = Some(url.clone()); } continue; }
                let better = match &best_exe { None => true, Some((_, _, bv)) => crate::updates::compare_version(&ver, bv) == std::cmp::Ordering::Greater };
                if better { best_exe = Some((url, name, ver)); }
            }
        }
    }
    // 页面脚本里的桌面安装清单 JSON（例如即梦的 desktop-release.json）。
    let mut json_urls: Vec<String> = Vec::new();
    if let Ok(re) = Regex::new(r#"https?://[^"'\s<>\\]+\.json(?:\?[^"'\s<>\\]*)?"#) {
        for t in &texts {
            for m in re.find_iter(t) {
                let u = m.as_str().trim_end_matches(['\\', ',', ')']).to_string(); let ul = u.to_lowercase();
                let relevant = ["desktop", "download", "release", "manifest", "version", "client"].iter().any(|k| ul.contains(k));
                if relevant && !ul.contains("mercury") && !json_urls.iter().any(|x| x == &u) { json_urls.push(u); }
            }
        }
    }
    for u in json_urls.iter().take(6) {
        if let Ok(body) = fetch_text_with_referer(u, page_url) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) {
                if let Some((dl, ver)) = pick_installer_from_json(&v) {
                    let url = dl.trim().to_string();
                    let name = if let Some(n) = head_installer_filename(&url) { n } else { url.split(['?', '#']).next().unwrap_or(&url).rsplit('/').next().unwrap_or("update.exe").to_string() };
                    let version = if !ver.is_empty() { ver } else { version_from_filename(&name) };
                    if !version.is_empty() { return Some((url, name, version)); }
                }
            }
        }
    }
    let mut paths: Vec<String> = Vec::new();
    if let Ok(re) = Regex::new(r#"["'\x60](/[A-Za-z0-9_\-/]{3,80})["'\x60]"#) {
        for t in &texts {
            for c in re.captures_iter(t) {
                let p = c[1].to_string(); let pl = p.to_lowercase();
                let relevant = ["download", "version", "config", "client", "upgrade", "package", "installer", "app", "cmsdata"].iter().any(|k| pl.contains(k));
                if relevant && !pl.contains('.') && p.len() <= 90 && !paths.contains(&p) { paths.push(p); }
            }
        }
    }
    for p in ["/api/client_version", "/api/config", "/api/version", "/api/download", "/api/client/config", "/api/app/version"] {
        if !paths.iter().any(|x| x == p) { paths.push(p.to_string()); }
    }
    paths.truncate(18);
    let mut api_urls: Vec<String> = Vec::new();
    for p in &paths {
        if p.contains("cmsdata") { api_urls.push(format!("{}{}?do=client&adCode=1", origin, p)); }
        api_urls.push(format!("{}{}", origin, p));
    }
    // API 候选分批并行探测（每批 6 个），命中即停，避免十几个接口串行等超时。
    let mut found_api: Option<(String, String, String)> = None;
    for batch in api_urls.chunks(6) {
        let results: Vec<Option<(String, String, String)>> = std::thread::scope(|scope| {
            let handles: Vec<_> = batch.iter().map(|u| scope.spawn(move || {
                let body = fetch_text_with_referer(u, page_url).ok()?;
                let v = serde_json::from_str::<serde_json::Value>(&body).ok()?;
                let (dl, ver) = pick_installer_from_json(&v)?;
                let url = dl.trim().to_string();
                let name = if let Some(n) = head_installer_filename(&url) { n } else { url.split(['?', '#']).next().unwrap_or(&url).rsplit('/').next().unwrap_or("update.exe").to_string() };
                let version = if !ver.is_empty() { ver } else { version_from_filename(&name) };
                if version.is_empty() { None } else { Some((url, name, version)) }
            })).collect();
            handles.into_iter().map(|h| h.join().unwrap_or(None)).collect()
        });
        if let Some(found) = results.into_iter().flatten().next() { found_api = Some(found); break; }
    }
    if let Some(found) = found_api { return Some(found); }
    // 最后退回脚本里写死的安装包 URL（仅当没有任何可用配置 API / 清单时）。
    if let Some(found) = best_exe { return Some(found); }
    if let Some(url) = stable_exe {
        let name = url.split(['?', '#']).next().unwrap_or(&url).rsplit('/').next().unwrap_or("update.exe").to_string();
        return Some((url, name, String::new()));
    }
    None
}

/// 解析独立版本来源页（更新日志 / Release Notes）里的最新版本号。
#[optimize(size)]
fn version_from_version_source(html: &str, custom_regex: &str) -> String {
    if !custom_regex.trim().is_empty() {
        if let Ok(re) = Regex::new(custom_regex.trim()) {
            if let Some(c) = re.captures(html) {
                let v = c.get(1).or_else(|| c.get(0)).map(|m| m.as_str().trim().trim_start_matches(['v', 'V']).to_string()).unwrap_or_default();
                if !v.is_empty() { return v; }
            }
        }
        return String::new();
    }
    let mut cleaned = html.to_string();
    for pat in [r"(?is)<script\b[^>]*>.*?</script>", r"(?is)<style\b[^>]*>.*?</style>", r"(?is)<textarea\b[^>]*>.*?</textarea>"] {
        if let Ok(re) = Regex::new(pat) { cleaned = re.replace_all(&cleaned, " ").into_owned(); }
    }
    // 0) 优先从更新日志标题里取稳定版版本号：
    //    - 跳过带「灰度中 / 内测 / Beta / RC / Preview」等非公开状态标签的条目（标题内或标题后紧邻的一小段里出现即跳过），
    //      例如 ego lite 最新一条 0.6.6.28 标了「灰度中」，官方稳定最新版仍是下一条 0.6.5.39；
    //    - 在剩余稳定条目里取最高版本，避免某些更新日志不是严格倒序时拿错。
    let unstable_label = |text: &str| -> bool {
        let t = text.to_lowercase();
        let zh = ["灰度", "内测", "封测", "公测", "测试版", "测试中", "预览版", "抢先", "尝鲜", "限流", "分批", "部分用户", "白名单", "定向推送", "定向用户", "仅部分用户", "抽签", "候补"];
        if zh.iter().any(|k| t.contains(k)) { return true; }
        Regex::new(r"(?i)\b(beta|alpha|rc\d*|preview|canary|nightly|insider|early access|experimental|release candidate|rolling out)\b").ok().map(|re| re.is_match(&t)).unwrap_or(false)
    };
    let strip_tags = |s: &str| -> String { Regex::new(r"(?is)<[^>]+>").ok().map(|t| t.replace_all(s, " ").into_owned()).unwrap_or_else(|| s.to_string()) };
    if let Ok(hre) = Regex::new(r"(?is)<h[1-4][^>]*>(.*?)</h[1-4]>") {
        if let Ok(vre) = Regex::new(r"\bv?(\d+\.\d+(?:\.\d+){0,3})\b") {
            let mut saw_any = false;
            let mut best_heading = String::new();
            for hc in hre.captures_iter(&cleaned) {
                let inner = strip_tags(&hc[1]);
                let Some(vm) = vre.captures(&inner) else { continue };
                let v = vm[1].trim().trim_start_matches(['v', 'V']).to_string();
                if v.is_empty() { continue; }
                saw_any = true;
                // 状态标签可能写在标题里（ego: h2 内 span「（灰度中）」），也可能紧跟在标题下方，检查到下一个标题之前的前 300 字。
                let after_raw = &cleaned[hc.get(0).map(|m| m.end()).unwrap_or(0)..];
                let until_next = Regex::new(r"(?is)<h[1-4][\s>]").ok().and_then(|r| r.find(after_raw)).map(|m| &after_raw[..m.start()]).unwrap_or(after_raw);
                let snippet: String = strip_tags(&until_next.chars().take(320).collect::<String>());
                if unstable_label(&format!("{} {}", inner, snippet)) { continue; }
                if best_heading.is_empty() || crate::updates::compare_version(&v, &best_heading) == std::cmp::Ordering::Greater { best_heading = v; }
            }
            if !best_heading.is_empty() { return best_heading; }
            if saw_any { return String::new(); }
        }
    }
    let mut best = String::new();
    let mut consider = |v: &str, best: &mut String| {
        let v = v.trim().trim_start_matches(['v', 'V']);
        if v.is_empty() { return; }
        if best.is_empty() || crate::updates::compare_version(v, best) == std::cmp::Ordering::Greater { *best = v.to_string(); }
    };
    // 1) 可见文本里的 vX.Y.Z / VX.Y.Z（更新日志常见标题写法），取最高版本
    if let Ok(re) = Regex::new(r"(?i)\bv(\d+\.\d+(?:\.\d+){0,3})\b") {
        for c in re.captures_iter(&cleaned) { if let Some(m) = c.get(1) { consider(m.as_str(), &mut best); } }
    }
    // 2) 可见文本里的 "版本 1.2.3" / "Version 1.2.3" / "version: 1.2.3"
    if best.is_empty() {
        if let Ok(re) = Regex::new(r#"(?i)(?:版本|version)["']?\s*[:：]?\s*["']?\s*v?(\d+\.\d+(?:\.\d+){0,3})"#) {
            for c in re.captures_iter(&cleaned) { if let Some(m) = c.get(1) { consider(m.as_str(), &mut best); } }
        }
    }
    // 3) 可见文本里的普通版本号（跳过标签属性/静态资源文件名/长数字串）
    if best.is_empty() {
        if let Ok(re) = Regex::new(r"\bv?(\d+\.\d+(?:\.\d+){0,3})\b") {
            for c in re.captures_iter(&cleaned) {
                let Some(m) = c.get(1) else { continue };
                let before = &cleaned[..m.start()];
                if before.rfind('<') > before.rfind('>') { continue; }
                if before.ends_with('.') || before.ends_with('/') || before.ends_with('-') || before.ends_with('_') { continue; }
                let al = cleaned[m.end()..].trim_start().to_lowercase();
                if [".js", ".css", ".png", ".jpg", ".svg", ".webp", ".woff", ".woff2", ".ico", ".dmg", ".exe", ".zip"].iter().any(|e| al.starts_with(e)) { continue; }
                consider(m.as_str(), &mut best);
            }
        }
    }
    // 4) Next.js/SPA 把更新日志放在 script 内嵌 JSON 里：只认 "version":"x" / 版本 / vX.Y.Z 这类明确标记
    if best.is_empty() {
        if let Ok(re) = Regex::new(r#"(?i)(?:"version"\s*:\s*"|版本\s*[:：]?\s*|version\s*[:：]?\s*|\bv)(\d+\.\d+(?:\.\d+){0,3})"#) {
            for c in re.captures_iter(html) { if let Some(m) = c.get(1) { consider(m.as_str(), &mut best); } }
        }
    }
    best
}

pub fn check_source(src: &WebSource) -> WebSource {
    let mut s = src.clone();
    s.checked_at = crate::util::now_unix();
    if s.program.trim().is_empty() && !s.name.trim().is_empty() { s.program = s.name.clone(); }
    if let Ok(programs) = crate::inventory::list_programs() { s.local_version = refresh_local(&s, &programs); }
    let mut manual_version = s.manual_version.trim().trim_start_matches(['v', 'V']).to_string();
    let mut direct_download = s.direct_download_url.trim().to_string();
    let mut probed_name = String::new();
    let url_named_installer = url_installer_name(&s.url).map(|n| !version_from_filename(&n).is_empty()).unwrap_or(false);
    s.fixed_link = url_named_installer && s.direct_download_url.trim().is_empty();
    // URL 本身以 .exe/.msi 结尾时，直接视为安装包直链：不抓 HTML，也不依赖 HEAD 是否成功。
    if direct_download.is_empty() && s.version_regex.trim().is_empty() && s.download_regex.trim().is_empty() && manual_version.is_empty() {
        if let Some(name) = url_installer_name(&s.url) {
            direct_download = s.url.trim().to_string();
            probed_name = name.clone();
            manual_version = version_from_filename(&name);
        }
    }
    // 官网“下载”按钮直接返回安装包（如 /download/windows 返回 exe）时，用 HEAD 读取 Content-Disposition 自动得到文件名与版本。
    if !direct_download.is_empty() {
        if let Some(name) = head_installer_filename(&direct_download) {
            probed_name = name.clone();
            if manual_version.is_empty() { manual_version = version_from_filename(&name); }
        }
    }
    if direct_download.is_empty() && !s.url.trim().is_empty() && s.version_regex.trim().is_empty() && s.download_regex.trim().is_empty() && manual_version.is_empty() {
        if let Some(name) = head_installer_filename(&s.url) {
            direct_download = s.url.trim().to_string(); probed_name = name.clone();
            if manual_version.is_empty() { manual_version = version_from_filename(&name); }
        }
    } else if !s.url.trim().is_empty() && s.version_regex.trim().is_empty() && s.download_regex.trim().is_empty() && manual_version.is_empty() {
        if let Some(name) = head_installer_filename(&s.url) { direct_download = s.url.trim().to_string(); probed_name = name.clone(); manual_version = version_from_filename(&name); }
    }
    if !probed_name.is_empty() {
        s.download_filename = probed_name.clone();
        // 只给了下载链接时，名称/程序名默认取文件名里的产品名（去掉版本号及之后的部分）。
        let stem = probed_name.rsplit_once('.').map(|(a, _)| a).unwrap_or(probed_name.as_str());
        let cut = Regex::new(r"(?i)[-_ ]?v?\d+\.\d+").ok().and_then(|re| re.find(stem)).map(|m| m.start()).unwrap_or(stem.len());
        let derived = stem[..cut].trim_matches(|c: char| c == '-' || c == '_' || c == ' ').to_string();
        let host = s.url.split('/').nth(2).unwrap_or("").to_string();
        let generic = s.name.trim().is_empty() || s.name.trim() == host || s.name.starts_with("http") || s.name == "网页更新源";
        if derived.len() >= 2 && generic {
            s.name = derived.clone();
            if s.program.trim().is_empty() || s.program.trim() == host { s.program = derived; }
        }
    }
    let html = if s.url.trim().is_empty() || (!manual_version.is_empty() && !direct_download.is_empty() && s.version_regex.trim().is_empty() && s.download_regex.trim().is_empty()) {
        String::new()
    } else {
        match fetch(&s.url) { Ok(h) => h, Err(e) => { if !manual_version.is_empty() && !direct_download.is_empty() { String::new() } else { s.status = "error".into(); s.reason = e; return s; } } }
    };
    // 页面文本里没有可信版本号时（例如网易云音乐是 JS SPA），探测页面里的下载入口：跟随重定向读取最终安装包文件名和版本。
    let mut probed_candidate_url = String::new();
    if direct_download.is_empty() && manual_version.is_empty() && s.version_regex.trim().is_empty() && s.download_regex.trim().is_empty() && !html.is_empty() {
        for u in auto_download_candidates(&html, &s.url) {
            if let Some(name) = head_installer_filename(&u) {
                let v = version_from_filename(&name);
                if !v.is_empty() { manual_version = v; probed_candidate_url = u; s.download_filename = name; break; }
            }
        }
    }
    if probed_candidate_url.is_empty() && direct_download.is_empty() && manual_version.is_empty() && s.version_regex.trim().is_empty() && s.download_regex.trim().is_empty() && !html.is_empty() {
        if let Some((url, name, ver)) = discover_spa_download(&html, &s.url) { probed_candidate_url = url; s.download_filename = name; manual_version = ver; }
    }
    let mut version_page_version = String::new();
    let mut version_page_error = String::new();
    if !s.version_source_url.trim().is_empty() {
        match fetch(&s.version_source_url) {
            Ok(vh) => { version_page_version = version_from_version_source(&vh, &s.version_source_regex); if version_page_version.is_empty() { version_page_error = "版本来源页未解析到版本号，请填写版本号正则（捕获组 1 为版本号）".into(); } }
            Err(e) => { version_page_error = format!("版本来源页抓取失败：{e}"); }
        }
    }
    let latest = if !version_page_version.is_empty() { version_page_version } else if !manual_version.is_empty() { manual_version } else if !s.version_regex.trim().is_empty() {
        match Regex::new(&s.version_regex) { Ok(re) => re.captures(&html).and_then(|c| c.get(1).or_else(|| c.get(0))).map(|m| m.as_str().trim().trim_start_matches(['v', 'V']).to_string()).unwrap_or_default(), Err(e) => { s.status = "error".into(); s.reason = format!("版本正则无效：{e}"); return s; } }
    } else { auto_version(&html) };
    if latest.is_empty() { s.status = "error".into(); if !probed_candidate_url.is_empty() { s.download_url = probed_candidate_url.clone(); } if !version_page_error.is_empty() { s.reason = version_page_error.clone(); } else if !s.download_url.is_empty() { s.reason = format!("已找到下载直链 {}，但无法自动得到版本号：可填写版本来源页（更新日志/Release Notes），或在高级设置填版本号正则", s.download_url); } else { s.reason = "未在网页中匹配到版本号，请填写版本号正则（捕获组 1 为版本号）或版本来源页".into(); } return s; }
    s.latest_version = latest;
    let download = if !direct_download.is_empty() { direct_download } else if !s.download_regex.trim().is_empty() {
        match Regex::new(&s.download_regex) { Ok(re) => re.captures(&html).and_then(|c| c.get(1).or_else(|| c.get(0))).map(|m| resolve(&s.url, m.as_str())).unwrap_or_default(), Err(e) => { s.status = "error".into(); s.reason = format!("下载链接正则无效：{e}"); return s; } }
    } else if !probed_candidate_url.is_empty() { probed_candidate_url } else { auto_download(&html, &s.url) };
    s.download_url = prefer_www_host(&s.url, &download);
    if s.download_url.is_empty() { s.status = "error".into(); s.reason = "未解析到下载链接：可填写固定版本号 + 安装包直链，或下载链接正则".into(); return s; }
    s.status = "ok".into();
    s.reason = if s.local_version.trim().is_empty() { format!("源上 {} · 未匹配到本机已安装版本", s.latest_version) } else if crate::updates::compare_version(&s.latest_version, &s.local_version) == std::cmp::Ordering::Greater { format!("本地 {} ，源上 {}", s.local_version, s.latest_version) } else { format!("已是最新：本地 {} ，源上 {}", s.local_version, s.latest_version) };
    if s.fixed_link { s.reason.push_str(" · 固定版本直链（只能检测该版本，官网发新版后需更换链接）"); }
    s
}

pub fn upsert(db: &mut store::Db, src: WebSource) -> Result<(), String> {
    if let Some(slot) = db.web_sources.iter_mut().find(|s| s.id == src.id) { *slot = src; } else { db.web_sources.push(src); }
    store::save(db)
}

pub fn download(src: &WebSource) -> Result<serde_json::Value, String> {
    if src.download_url.trim().is_empty() { return Err("这个网页源没有解析到安装包下载链接，请填写下载链接正则".into()); }
    let clean_url = src.download_url.split(['?', '#']).next().unwrap_or(&src.download_url);
    let mut name = if !src.download_filename.trim().is_empty() { src.download_filename.clone() } else { clean_url.rsplit('/').next().unwrap_or("update.bin").to_string() };
    if name.is_empty() || !name.contains('.') { name = "update.bin".into(); }
    let name: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || ". _-()".contains(*c)).collect();
    let dir = store::repo_path(); std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    crate::features::set_download_progress(&src.id, "downloading", 0, None, true);
    let sha = match crate::updates::download_asset_with_progress(&src.download_url, &dir, &name, None, |downloaded, total| crate::features::set_download_progress(&src.id, "downloading", downloaded, total, true)) {
        Ok(s) => s,
        Err(e) => { crate::features::set_download_progress(&src.id, "error", 0, None, false); return Err(e); }
    };
    let path = dir.join(&name);
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    crate::features::set_download_progress(&src.id, "verifying", size, Some(size.max(1)), true);
    let (signed, status, _detail) = crate::features::authenticode(&path);
    let mut db = store::load();
    if let Some(slot) = db.web_sources.iter_mut().find(|s| s.id == src.id) { slot.asset = name.clone(); slot.asset_sha256 = sha.clone(); slot.download_ready = true; slot.status = "ok".into(); slot.reason = format!("已下载到本地仓库 · SHA-256 {} · Windows 签名 {}", &sha[..sha.len().min(16)], if signed { "有效" } else { "未签名（仅作记录）" }); }
    store::save(&db)?;
    crate::features::set_download_progress(&src.id, "done", size, Some(size.max(1)), false);
    Ok(serde_json::json!({"ok":true,"file":name,"sha256":sha,"signed":signed,"signature_status":status}))
}

/// 对已下载的网页源安装包执行静默安装，并自动做安装前后快照追踪，成功后更新本地版本。
pub fn install_downloaded(id: &str) -> Result<serde_json::Value, String> {
    let db = store::load();
    let src = db.web_sources.iter().find(|s| s.id == id).cloned().ok_or("找不到网页更新源")?;
    if src.asset.trim().is_empty() { return Err("还没有下载安装包，请先点「下载安装包」".into()); }
    let path = store::repo_path().join(src.asset.rsplit(['/', '\\']).next().unwrap_or(""));
    if !path.is_file() { return Err("本地仓库里找不到下载好的安装包，请重新下载".into()); }
    let sha = crate::util::sha256_file(&path).map_err(|e| format!("无法计算安装包 SHA-256：{e}"))?;
    if !src.asset_sha256.trim().is_empty() && !src.asset_sha256.eq_ignore_ascii_case(&sha) { return Err("安装包 SHA-256 与下载时记录不一致，已拒绝安装".into()); }
    // 按文件头识别安装器类型：MSI / NSIS / Inno / InstallShield 静默安装；识别不了的类型改为显示安装器窗口，交给用户确认。
    let kind = crate::installer::sniff(&path);
    if !matches!(kind, crate::installer::Kind::Msi | crate::installer::Kind::Nsis | crate::installer::Kind::Inno | crate::installer::Kind::InstallShield | crate::installer::Kind::WixBurn | crate::installer::Kind::Unknown) {
        return Err("这个安装包不是受支持的安装格式。".into());
    }
    if let Ok(programs) = crate::inventory::list_programs() {
        let target = base_program_name(if src.program.trim().is_empty() { &src.name } else { &src.program });
        if let Some(inst) = programs.iter().find(|p| !target.is_empty() && base_program_name(&p.name) == target) {
            let loc = inst.install_location.trim().trim_matches('"').to_string();
            if !loc.is_empty() { let stopped = crate::uninstall::kill_processes_using(&loc); if !stopped.is_empty() { std::thread::sleep(std::time::Duration::from_millis(800)); } }
        }
    }
    let before = crate::snapshot::capture(7);
    let started = crate::util::now_unix();
    let trace_id = format!("tr-{}", started);
    let installer_size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let (_silent, code, installer_note) = crate::installer::run(&path, true)?;
    crate::inventory::invalidate_cache();
    let wait_restart = code == 3010 || code == 1641;
    let success = code == 0 || wait_restart;
    let after = crate::snapshot::capture(7);
    let events = crate::trace::diff(&before, &after);
    let allowed: String = src.latest_version.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect();
    let parsed_version = if allowed.is_empty() { src.latest_version.clone() } else { allowed };
    // 安装后回读本机真实登记：优先按追踪事件命中的安装目录匹配，其次按程序名匹配，拿到安装后的程序名和版本。
    let programs_after = if success { crate::inventory::list_programs().unwrap_or_default() } else { Vec::new() };
    let target = base_program_name(if src.program.trim().is_empty() { &src.name } else { &src.program });
    let target_norm: String = target.chars().filter(|c| c.is_alphanumeric()).collect();
    let bound_match = if src.bound_program_id.trim().is_empty() { None } else { programs_after.iter().find(|p| p.id == src.bound_program_id) };
    let matched = bound_match.or_else(|| programs_after.iter().find(|p| {
        let loc = crate::util::norm_path(&p.install_location).trim_end_matches(['\\', '/']).to_lowercase();
        if loc.is_empty() { return false; }
        let prefix_bs = format!("{}\\", loc); let prefix_fs = format!("{}/", loc);
        events.iter().any(|e| match e { crate::trace::Event::CreateFile { path, .. } => { let ep = crate::util::norm_path(path).to_lowercase(); ep == loc || ep.starts_with(&prefix_bs) || ep.starts_with(&prefix_fs) }, _ => false })
    })).or_else(|| programs_after.iter().find(|p| {
        let n: String = p.name.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
        !target_norm.is_empty() && n.len() >= 2 && (n == target_norm || n.contains(&target_norm) || target_norm.contains(&n))
    }));
    let actual_program = matched.map(|p| p.name.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| if src.program.trim().is_empty() { src.name.clone() } else { src.program.clone() });
    let actual_version = matched.map(|p| p.version.trim().trim_start_matches(['v', 'V']).to_string()).filter(|v| !v.is_empty()).unwrap_or_else(|| parsed_version.clone());
    let matched_name = matched.map(|p| p.name.clone()).unwrap_or_default();
    let note = if wait_restart { format!("网页源安装包正常退出，等待重启（{installer_note}）") } else if success { format!("网页源安装包正常退出（{installer_note}）") } else { format!("网页源安装包退出码 {code}（{installer_note}）") };
    let rec = crate::trace::TraceRecord { id: trace_id.clone(), created: started, duration_ms: crate::util::now_unix().saturating_sub(started) * 1000, installer: path.to_string_lossy().to_string(), installer_sha256: sha.clone(), installer_size, publisher: String::new(), version: actual_version.clone(), events: events.clone(), net_bytes: crate::trace::net_bytes(&events), note: note.clone() };
    let _ = crate::trace::save(&rec);
    let mut db = store::load();
    let now = crate::util::now_unix();
    db.captures.push(store::CaptureEntry { id: trace_id.clone(), created: started, installer: rec.installer.clone(), program: actual_program.clone(), event_count: events.len(), net_bytes: rec.net_bytes, done: success });
    if let Some(slot) = db.web_sources.iter_mut().find(|s| s.id == id) {
        slot.download_ready = false;
        if success {
            slot.program = actual_program.clone();
            slot.local_version = actual_version.clone();
            if matched.is_some() { slot.name = actual_program.clone(); }
            if let Some(p) = matched { slot.bound_program_id = p.id.clone(); }
            slot.status = "ok".into();
            slot.reason = if matched_name.is_empty() { format!("已追踪安装 · 本地版本 {}（未找到匹配的安装登记）· 记录 {} 条变化 · 退出码 {code}", actual_version, events.len()) } else { format!("已追踪安装 · 本地程序 {} {} · 记录 {} 条变化 · 退出码 {code}", actual_program, actual_version, events.len()) };
        }
        else { slot.reason = format!("安装程序返回退出码 {code}，追踪记录已保存 {}", events.len()); }
    }
    store::add_history(&mut db, store::HistoryEntry { id: format!("h-{now}-upgrade-web"), created: now, title: format!("升级 {} 到 {}", actual_program, actual_version), action: "upgrade".into(), program: actual_program.clone(), result: if success { if wait_restart { "warn" } else { "ok" } } else { "error" }.into(), detail: format!("网页源更新，旧版 {}，新版 {}，安装包 {}，SHA-256 {}，退出码 {code}；已自动记录追踪 {} 条变化（{}）", src.local_version, actual_version, src.asset, sha, events.len(), note), undo: None, rollback_state: "none".into() });
    store::save(&db)?;
    Ok(serde_json::json!({"ok":success,"code":code,"restart":wait_restart,"trace_id":trace_id,"events":events.len(),"message":if wait_restart { "安装完成，需要重启" } else if success { "追踪安装完成，已记录安装前后变化" } else { "安装程序返回非零退出码" }}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prefer_www_host_fixes_missing_www_prefix() {
        assert_eq!(prefer_www_host("https://www.everauto.net/", "https://everauto.net/down/zTasker_2.3.14_Setup.exe"), "https://www.everauto.net/down/zTasker_2.3.14_Setup.exe");
        assert_eq!(prefer_www_host("https://www.example.com/", "https://cdn.example.com/app.exe"), "https://cdn.example.com/app.exe");
        assert_eq!(prefer_www_host("https://example.com/", "https://example.com/app.exe"), "https://example.com/app.exe");
    }
    #[test]
    fn parses_relative_links_and_versions() {
        assert_eq!(resolve("https://example.com/download/page.html", "/files/app.exe"), "https://example.com/files/app.exe");
        let html = r#"<a href="/files/App-2.1.0-x64.exe">Download</a><p>Version: v2.1.0</p>"#;
        assert_eq!(auto_version(html), "2.1.0");
        assert_eq!(auto_download(html, "https://example.com/download/page.html"), "https://example.com/files/App-2.1.0-x64.exe");
    }
    #[test]
    fn extracts_version_from_download_filename() {
        assert_eq!(version_from_filename("3D-Future-Home-1.0.0-Windows-x64-1224.2112.exe"), "1.0.0.1224.2112");
        assert_eq!(version_from_filename("Nomo_0.8.1_x64-setup.exe"), "0.8.1");
        assert_eq!(header_filename("attachment; filename=\"3D-Future-Home-1.0.0-Windows-x64-1224.2112.exe\""), "3D-Future-Home-1.0.0-Windows-x64-1224.2112.exe");
    }
    #[test]
    fn detects_binary_installer_url_without_fetching() {
        let url = "https://issuepcdn.baidupcs.com/issue/netdisk/yunguanjia/x64/BaiduNetdisk_8.11.7.101_x64.exe";
        assert_eq!(url_installer_name(url).as_deref(), Some("BaiduNetdisk_8.11.7.101_x64.exe"));
        assert_eq!(version_from_filename("BaiduNetdisk_8.11.7.101_x64.exe"), "8.11.7.101");
    }
    #[test]
    fn ignores_script_versions_and_prefers_latest_download_entry() {
        let html = r#"<script>var sdk='/static/js/p2p-xy-sdk.2.1.12.1.min.js';</script><a href="https://music.163.com/download">下载</a><a href="https://music.163.com/download/pc/latest">PC版下载</a>"#;
        assert_eq!(auto_version(html), "");
        let c = auto_download_candidates(html, "https://music.163.com/#/download");
        assert_eq!(c.first().map(String::as_str), Some("https://music.163.com/download/pc/latest"));
    }
    #[test]
    fn prefers_official_top_level_win_installer_over_channel_packages() {
        let v: serde_json::Value = serde_json::from_str(r#"{"data":{"winInstallerUrl":"https://umcdn.quark.cn/x/QuarkCloudDrivePC_V7.7.5.841_pc_mini.exe","clouddrive_backup_packages":{"1":{"winInstallerUrl":"https://pdds.quark.cn/x/QuarkCloudDrive_v3.24.0_release.exe"}},"packages":[{"url":"https://umcdn.quark.cn/x/QuarkCloudDrivePC_v3.24.0_pc.exe","version":"3.24.0"}]}}"#).unwrap();
        let (url, ver) = pick_installer_from_json(&v).expect("installer");
        assert_eq!(url, "https://umcdn.quark.cn/x/QuarkCloudDrivePC_V7.7.5.841_pc_mini.exe");
        assert_eq!(ver, "7.7.5.841");
    }
    #[test]
    fn ignores_tag_attribute_numbers_but_finds_visible_version() {
        assert_eq!(auto_version("<svg width=\"120.407\" height=\"24\" viewBox=\"0 0 120.407 24\">x</svg><p>版本 3.1.46</p>"), "3.1.46");
    }
    #[test]
    fn version_source_prefers_changelog_heading_and_supports_custom_regex() {
        let ego_changelog = "<h2>ego(lite) 0.6.6.28（灰度中）</h2><p>灰度发布，仅部分用户可见</p><h2>ego(lite) 0.6.5.39</h2><p>正式版</p><h2>ego(lite) 0.6.5.36</h2>";
        assert_eq!(version_from_version_source(ego_changelog, ""), "0.6.5.39");
        assert_eq!(version_from_version_source("<h2>ego(lite) 0.6.6.28</h2><p>（灰度中）</p>", ""), "");
        assert_eq!(version_from_version_source("<h2>ego(lite) 0.6.5.39</h2><h2>ego(lite) 0.6.6.28 Beta</h2>", ""), "0.6.5.39");
        assert_eq!(version_from_version_source("<h2>版本 2.0.0 RC1</h2><h2>版本 1.9.0</h2>", ""), "1.9.0");
        assert_eq!(version_from_version_source("<p>版本号：v1.2.3</p>", ""), "1.2.3");
        assert_eq!(version_from_version_source("版本发布：9.8.7", "发布：([0-9.]+)"), "9.8.7");
        assert_eq!(version_from_version_source("<h2>Release 2.0.0</h2>", "<h2>Release ([0-9.]+)</h2>"), "2.0.0");
    }
    #[test]
    fn picks_windows_installer_from_config_json() {
        let v: serde_json::Value = serde_json::from_str(r#"{"data":{"darwin_local_version":"9.9.9","macDmgUrl":"https://x/App_v9.9.9.dmg","winInstallerUrl":"https://x/App_v1.2.3_x64.exe"}}"#).unwrap();
        let (url, ver) = pick_installer_from_json(&v).expect("installer");
        assert_eq!(url, "https://x/App_v1.2.3_x64.exe");
        assert_eq!(ver, "1.2.3");
    }
    #[test]
    fn manual_version_and_direct_link_work_without_page_parse() {
        let src = WebSource { id: "x".into(), name: "3D Future Home".into(), program: "".into(), url: "https://cn.3dhome.life/download/windows".into(), manual_version: "v1.0.0".into(), direct_download_url: "https://example.com/3D-Future-Home-1.0.0-Windows-x64-1224.2112.exe".into(), ..Default::default() };
        let c = check_source(&src);
        assert_eq!(c.status, "ok");
        assert_eq!(c.latest_version, "1.0.0");
        assert_eq!(c.download_url, "https://example.com/3D-Future-Home-1.0.0-Windows-x64-1224.2112.exe");
    }
}
