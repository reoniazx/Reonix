use reonix_probe::{layout, locked, task};
use std::{sync::Mutex, time::Duration};
#[repr(C)]
struct Record {
    flag: bool,
    id: u64,
    tag: u8,
}
fn main() {
    let record = Record {
        flag: false,
        id: 1,
        tag: 0,
    };
    layout!(Record, &record, flag, id, tag);
    let lock = Mutex::new(0);
    std::thread::scope(|scope| {
        let guard = lock.lock().unwrap();
        scope.spawn(|| locked("queue", &lock, |n| *n += 1));
        std::thread::sleep(Duration::from_millis(30));
        drop(guard);
    });
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(async {
            tokio::spawn(task("timer", tokio::time::sleep(Duration::from_millis(10))))
                .await
                .unwrap();
            let child = tokio::spawn(task("cancelled", std::future::pending::<()>()));
            child.abort();
            assert!(child.await.unwrap_err().is_cancelled());
        });
}
