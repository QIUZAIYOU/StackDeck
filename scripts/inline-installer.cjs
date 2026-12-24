const fs = require('fs');
const p = 'installer-ui/ui/index.html';
let h = fs.readFileSync(p, 'utf8');
const js = fs.readFileSync('installer-ui/ui/app.js', 'utf8');
const re = /<script>[\s\S]*?<\/script>\s*<\/body>/;
if (!re.test(h)) throw new Error('installer script slot not found');
h = h.replace(re, '<script>\n' + js + '\n</script>\n</body>');
fs.writeFileSync(p, h);
console.log('inlined', h.length);
