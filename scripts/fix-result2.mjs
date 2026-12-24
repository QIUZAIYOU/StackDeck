import fs from "node:fs";
const dir = "D:/Github/SoftwareManager/crates/stackcore/src/";
const fix = {
  "inventory.rs": [
    ["pub fn list_programs() -> Result<Vec<Program>> {", "pub fn list_programs() -> std::result::Result<Vec<Program>, String> {"],
  ],
  "uninstall.rs": [
    ["pub fn quarantine(item: &Residual, date: &str) -> Result<Vec<UndoItem>, String> {", "pub fn quarantine(item: &Residual, date: &str) -> std::result::Result<Vec<UndoItem>, String> {"],
  ],
  "updates.rs": [
    ["pub fn fetch_releases(repo: &str, token: Option<&str>) -> Result<Vec<serde_json::Value>, String> {", "pub fn fetch_releases(repo: &str, token: Option<&str>) -> std::result::Result<Vec<serde_json::Value>, String> {"],
    ['out.push((format!("{}/{}", org, name_slug), "按发布者与程序名推测"));', 'out.push((format!("{}/{}", org, name_slug), "按发布者与程序名推测".to_string()));'],
  ],
  "registry.rs": [
    ["pub fn get_bytes(root: &str, path: &str, name: &str) -> Option<Vec<u8>> {\n    let k = open(root, path)?;\n    k.get_value::<Vec<u8>, _>(name).ok()\n}", "pub fn get_bytes(root: &str, path: &str, name: &str) -> Option<Vec<u8>> {\n    let k = open(root, path)?;\n    k.get_raw_value(name).ok().map(|v| v.bytes)\n}"],
  ],
};
for (const [f, pairs] of Object.entries(fix)) {
  const p = dir + f;
  let s = fs.readFileSync(p, "utf8");
  for (const [a, b] of pairs) {
    if (!s.includes(a)) console.log("MISS", f, a.slice(0, 50));
    s = s.split(a).join(b);
  }
  fs.writeFileSync(p, s);
}
console.log("fix2 done");
