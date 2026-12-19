use rocksdb::{WriteBatch, WriteOptions, DB};

#[test]
fn synchronous_batch_survives_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let db = DB::open_default(dir.path()).unwrap();
    let mut batch = WriteBatch::default();
    batch.put(b"first", b"1");
    batch.put(b"second", b"2");
    let mut options = WriteOptions::default();
    options.set_sync(true);
    db.write_opt(batch, &options).unwrap();
    drop(db);

    let db = DB::open_default(dir.path()).unwrap();
    assert_eq!(db.get(b"first").unwrap().unwrap(), b"1");
    assert_eq!(db.get(b"second").unwrap().unwrap(), b"2");
}
