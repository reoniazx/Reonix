use tree_sitter::{Parser, Tree};

macro_rules! dialects {
    ($($id:ident, $name:literal, $syntax:literal, $grammar:path, [$($ext:literal),+], $example:literal;)+) => {
        #[derive(Clone,Copy,Debug,PartialEq,Eq)]
        pub enum Dialect { $($id,)+ }
        impl Dialect {
            pub fn detect(ext:&str)->Option<Self>{
                match ext { $($($ext)|+ => Some(Self::$id),)+ _=>None }
            }
            pub fn name(self)-> &'static str {match self { $(Self::$id=>$name,)+ }}
            pub fn syntax(self)-> &'static str {match self { $(Self::$id=>$syntax,)+ }}
            pub fn parse(self,text:&str)->Result<Tree,String>{
                let mut parser=Parser::new();
                let grammar=match self {$(Self::$id=>$grammar,)+};
                parser.set_language(&grammar.into()).map_err(|e|e.to_string())?;
                parser.parse(text,None).ok_or_else(||"Parsing interrupted".into())
            }
        }
        #[cfg(test)]
        pub const EXAMPLES:&[(Dialect,&str)]=&[$((Dialect::$id,$example),)+];
    }
}

dialects! {
    C,"C","c",tree_sitter_c::LANGUAGE,["c","h"],"int sum(int n){ int x=0; for(int i=0;i<n;i++){x+=i;} return x; }";
    Cpp,"C++","cpp",tree_sitter_cpp::LANGUAGE,["cpp","hpp","cxx","cc","hh","hxx","ipp"],"int sum(int n){ int x=0; for(int i=0;i<n;i++){x+=i;} return x; }";
    Python,"Python","python",tree_sitter_python::LANGUAGE,["py","pyi","pyw"],"def sum(n):\n    x=0\n    for i in range(n):\n        x+=i\n    return x";
    Js,"JavaScript","javascript",tree_sitter_javascript::LANGUAGE,["js","jsx","mjs","cjs"],"function sum(n){let x=0; for(let i=0;i<n;i++){x+=i;} return x;}";
    Ts,"TypeScript","typescript",tree_sitter_typescript::LANGUAGE_TYPESCRIPT,["ts","mts","cts"],"function sum(n:number){let x=0;for(let i=0;i<n;i++){x+=i;}return x;}";
    Tsx,"TypeScript","tsx",tree_sitter_typescript::LANGUAGE_TSX,["tsx"],"const sum=(n:number)=>{let x=0;for(let i=0;i<n;i++){x+=i;}return <b>{x}</b>};";
    Go,"Go","go",tree_sitter_go::LANGUAGE,["go"],"package main\nfunc sum(n int) int {x:=0;for i:=0;i<n;i++ {x+=i};return x}\n";
    Java,"Java","java",tree_sitter_java::LANGUAGE,["java"],"class A {int sum(int n){int x=0;for(int i=0;i<n;i++){x+=i;}return x;}}";
    Cs,"C#","csharp",tree_sitter_c_sharp::LANGUAGE,["cs","csx"],"class A {int sum(int n){int x=0;for(int i=0;i<n;i++){x+=i;}return x;}}";
    Swift,"Swift","swift",tree_sitter_swift::LANGUAGE,["swift"],"func sum(_ n: Int) -> Int {var x=0; for i in 0..<n {x+=i}; return x}";
    Kotlin,"Kotlin","kotlin",tree_sitter_kotlin_ng::LANGUAGE,["kt","kts"],"fun sum(n:Int):Int {var x=0; for(i in 0..n){x+=i}; return x}";
    Dart,"Dart","text",tree_sitter_dart::LANGUAGE,["dart"],"int sum(int n){int x=0;for(int i=0;i<n;i++){x+=i;}return x;}";
    Php,"PHP","php",tree_sitter_php::LANGUAGE_PHP,["php","phtml"],"<?php function sum($n){$x=0;for($i=0;$i<$n;$i++){$x+=$i;}return $x;}";
    Ruby,"Ruby","ruby",tree_sitter_ruby::LANGUAGE,["rb","rake"],"def sum(n)\n x=0\n for i in 1..n\n x+=i\n end\n x\nend";
    Lua,"Lua","lua",tree_sitter_lua::LANGUAGE,["lua"],"function sum(n) local x=0; for i=1,n do x=x+i end; return x end";
    Zig,"Zig","zig",tree_sitter_zig::LANGUAGE,["zig"],"fn sum(n:usize) usize { var x:usize=0; for (0..n) |i| { x+=i; } return x; }";
}
