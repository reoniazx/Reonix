use super::*;

fn check(source: &str, expected: &[&str]) -> Vec<Scope> {
    let mut rows = rust_scopes(source).unwrap();
    rows.retain(|s| !s.module);
    assert_eq!(
        rows.iter().map(Scope::complexity).collect::<Vec<_>>(),
        expected
    );
    rows
}
fn evidence(s: &Scope, needle: &str) {
    assert!(
        s.findings.iter().any(|f| f.label.contains(needle)),
        "{} missing {needle}: {:?}",
        s.name,
        s.findings.iter().map(|f| &f.label).collect::<Vec<_>>()
    );
}

#[test]
fn progress_and_worklists() {
    let rows=check("
 fn count(n:usize){let mut i=0; while i<n {work(i);i+=1;}}
 fn halve(mut n:usize){loop {if n<=1 {break;} work(n);n/=2;}}
 fn conditional(){while i<n {if ok {i+=1;}}}
 fn change(){while i<n {i+=1;n+=1;}}
 fn drain(mut q:VecDeque<T>){while let Some(x)=q.pop_front(){work(x);}}
 fn heap(mut q:BinaryHeap<T>){loop {let Some(x)=q.pop() else {break}; work(x);}}
 fn regions(){let mut open=BinaryHeap::from([a]);loop {let Some(i)=open.pop() else {return};for j in boxes {open.push(j);}}}
 fn plan(){while let Some(i)=queue.pop_front(){if better(i){queue.push_back(i);}}}
 fn reset(){while field[j]!=N {j=field[j];}}
 ",&["O(n)","O(log n)","Unknown","Unknown","O(n)","O(n log n)","Unknown","Unknown","Unknown"]);
    evidence(&rows[6], "refill");
    evidence(&rows[7], "refill");
    evidence(&rows[8], "progress");
}
#[test]
fn typed_operations() {
    let rows = check(
        "
 fn a(v:&mut Vec<T>){v.insert(0,x);}
 fn b(v:&mut HashSet<T>){v.insert(x);}
 fn c(v:&mut HashMap<K,V>){v.insert(k,x);}
 fn d(v:&mut VecDeque<T>){v.push_back(x);}
 fn e(v:&mut BinaryHeap<T>){v.push(x);}
 fn f(v:&mut Vec<T>){v.push(x);}
 ",
        &["O(n)", "O(1)", "O(1)", "O(1)", "O(log n)", "O(1)"],
    );
    for r in rows {
        evidence(&r, "worst");
        evidence(&r, "amortized");
    }
}
#[test]
fn bounded_and_lazy() {
    let rows = check(
        "
 const HALF:usize=10; static A:[i32;2*HALF+1]=[0;21];
 fn turns(){for x in A.iter(){for y in ys {for z in zs {}}}}
 fn dynamic(){for i in 0..runtime {}}
 fn lazy(){let it=xs.iter().map(|x|ys.iter().count());}
 fn stored(){let it=xs.iter().map(|x|ys.iter().count());it.count();}
 fn take_two(){xs.iter().take(2).count();}
 fn selective(){xs.iter().filter(|x|ok(x)).take(2).collect::<Vec<_>>();}
 fn both(){xs.iter().zip([1,2]).count();}
 fn together(){[1].iter().chain(xs.iter()).count();}
 fn product(){xs.iter().flat_map(|_|ys.iter()).count();}
 fn closed(){for i in 0..(HALF*2+1){}}
 ",
        &[
            "O(n²)", "O(n)", "O(1)", "O(n²)", "O(1)", "O(n)", "O(1)", "O(n)", "O(n²)", "O(1)",
        ],
    );
    evidence(&rows[0], "21 × n²");
    evidence(&rows[9], "source size 21");
    assert_eq!(rows[5].space_rank(), Some((0, 0)));
}
#[test]
fn storage_flow() {
    let rows = check(
        "
 fn temp(){for i in ticks {let a=vec![0;n];let b=a;b.len();}}
 fn save(){let a=vec![0;n];let b=a;self.field=b;}
 fn give(){let a=vec![0;n];return a;}
 fn refill(){for i in ticks {self.buf.clear();let n=1;self.buf.extend(xs.iter());}}
 fn literal(){vec![0;2*3]}
 fn opaque(){custom![0;n]}
 ",
        &["O(n²)", "O(n)", "O(n)", "O(n²)", "O(1)", "Unknown"],
    );
    assert_eq!(rows[0].space_rank(), Some((1, 0)));
    assert_eq!(rows[0].space_traffic().as_deref(), Some("O(n²)"));
    evidence(&rows[1], "field");
    evidence(&rows[2], "returned");
    assert_eq!(rows[3].space_basis(), "possible_buffer_reuse");
}

#[test]
fn project_links() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::write(
        root.join("lib.rs"),
        "
 mod a;mod b;use crate::a::{walk as traverse,Worker};
 fn run(){for i in xs {traverse();}}
 fn via(w:&Worker){w.process();}
 fn other(){b::walk();}
 fn cycle(){a::again();}
 fn ambiguous(w:&Worker){w.work();}
 fn explicit(w:&Worker){<Worker as Process>::process(w);}
 fn dynamic(w:&dyn Process){w.process();}
 ",
    )
    .unwrap();
    std::fs::write(
        root.join("a.rs"),
        "
 pub fn walk(){for i in xs {}}
 pub struct Worker;
 impl Process for Worker {fn process(&self){walk();}}
 impl Process for Other {fn process(&self){}}
 impl A for Worker {fn work(&self){}}
 impl B for Worker {fn work(&self){walk();}}
 pub fn again(){crate::cycle();}
 ",
    )
    .unwrap();
    std::fs::write(root.join("b.rs"), "pub fn walk(){}").unwrap();
    let r = scan(root, &Cancellation::default());
    for (name, order) in [
        ("run", "O(n²)"),
        ("via", "O(n)"),
        ("other", "O(1)"),
        ("cycle", "Unknown"),
        ("ambiguous", "Unknown"),
        ("explicit", "O(n)"),
        ("dynamic", "Unknown"),
    ] {
        assert_eq!(
            r.scopes
                .iter()
                .find(|s| s.name == name)
                .unwrap()
                .complexity(),
            order,
            "{name}"
        );
    }
}

#[test]
fn constants_stored_sources_and_invalid_progress() {
    check(
        "
 const LIMIT:usize=7*3;
 fn fixed(){let mut i=0;while i<LIMIT{i+=1;}}
 fn stuck(){let mut i=0;while i<n{i*=2;}}
 fn movable(){while i<limit(){i+=1;}}
 fn init(){let a=xs.iter();let b=a.map(|x|ys.iter().count());b.sum();}
 fn limited(){(0..).take(LIMIT).sum();}
 fn decode(s:&str){s.bytes().filter(|x|ok(x)).collect::<Vec<_>>();}
 ",
        &["O(1)", "Unknown", "Unknown", "O(n²)", "O(1)", "O(n)"],
    );
}
#[test]
fn inspection_explains_macro_and_unknown() {
    let text = "fn example(n:usize){\n let b=vec![0;n];\n while check(){}\n}";
    let report = inspect_selection(
        Language::Rust,
        text,
        Span::new(0, text.len()),
        true,
        None,
        &Cancellation::default(),
    );
    let summary = report.summary.unwrap();
    evidence(&summary, "standard vec!");
    evidence(&summary, "progress");
    assert!(
        summary
            .findings
            .iter()
            .any(|f| f.line == 2 && f.code.contains("vec!"))
    );
}

#[test]
fn separate_work_output_and_overwritten_storage() {
    let rows = check(
        "
 fn returned(){xs.iter().map(|_|ys.iter().count())}
 fn discard(){let _=xs.iter().filter(|x|ys.iter().any(|y|x==y));}
 fn sparse(){for x in xs.iter().filter(|x|ok(x)).take(1){for y in ys {}}}
 fn store(){for i in ticks{let a=vec![0;n];self.field=a;}}
 fn reuse(){self.buf.clear();let input=xs.iter();self.buf.extend(input);}
 ",
        &["O(1)", "O(1)", "O(n)", "O(n²)", "O(n)"],
    );
    assert_eq!(rows[3].retained_items().as_deref(), Some("S(n)"));
    assert_eq!(rows[3].space_traffic().as_deref(), Some("O(n²)"));
    assert_eq!(rows[4].space_basis(), "possible_buffer_reuse");
}

#[test]
fn distinguish_unrelated_methods_and_limited_callbacks() {
    check(
        "
 fn startup(){(setup,view).chain();state.take();}
 fn limited(){xs.iter().map(|x|ys.iter().count()).take(2).sum();}
 fn opaque(){xs.iter().flat_map(build).count();}
 ",
        &["O(1)", "O(n)", "Unknown"],
    );
}
