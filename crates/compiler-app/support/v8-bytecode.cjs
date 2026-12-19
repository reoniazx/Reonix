// Compile only. Do not evaluate the selected module or resolve its imports.
const vm = require("node:vm");
const v8 = require("node:v8");
const path = process.argv[1];
let source = require("node:fs").readFileSync(path, "utf8");
if (/\.[cm]?ts$/i.test(path)) {
    source = require("node:module").stripTypeScriptTypes(source);
}
const compile = /\.c[jt]s$/i.test(path)
    ? text => new vm.Script(text, {filename: path})
    : text => new vm.SourceTextModule(text, {identifier: path});
compile("0");
v8.setFlagsFromString("--print-bytecode --no-lazy");
try {
    compile(source);
} finally {
    v8.setFlagsFromString("--no-print-bytecode");
}
