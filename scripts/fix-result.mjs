// 把 `Result<X, String>` 统一成 `std::result::Result<X, String>`，并把单参 `Result<T>` 补成 `Result<T, String>`
import fs from "node:fs";
const dir = "D:/Github/SoftwareManager/crates/stackcore/src/";
const files = fs.readdirSync(dir).filter(f => f.endsWith(".rs") && f !== "model.rs");

for (const f of files) {
  const p = dir + f;
  let s = fs.readFileSync(p, "utf8");
  // 双参：Result<...>, String> → std::result::Result<..., String>
  s = s.replace(/Result<([^<>]*?),\s*String>/g, (m, a) => "std::result::Result<" + a + ", String>");
  // 单参别名：Result<X> → std::result::Result<X, String>
  s = s.replace(/(?<!::)Result<([^<>,]+)>/g, (m, a) => "std::result::Result<" + a + ", String>");
  fs.writeFileSync(p, s);
}
// model.rs 去掉类型别名，避免和 std 冲突
let m = fs.readFileSync(dir + "model.rs", "utf8");
m = m.replace(/pub type Result<T> = std::result::Result<T, String>;\n/, "");
fs.writeFileSync(dir + "model.rs", m);
console.log("done");
