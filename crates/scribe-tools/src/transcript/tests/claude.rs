//! Bounded reads on append and retry, independent of elapsed time.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};

use crate::transcript::Touched;
use crate::transcript::claude::read_window;

struct Counted {
    file: File,
    bytes_read: usize,
}

impl Read for Counted {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = self.file.read(buf)?;
        self.bytes_read += count;
        Ok(count)
    }
}

impl Seek for Counted {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.file.seek(pos)
    }
}

#[test]
fn only_the_suffix_and_bounded_boundary_samples_are_read() {
    let mut file = tempfile::tempfile().unwrap();
    let history = b"{\"type\":\"ignored\"}\n".repeat(512);
    file.write_all(&history).unwrap();
    let meta = file.metadata().unwrap();
    let initial = read_window(&mut file, &meta, None, None, Touched::ReadAgain)
        .unwrap()
        .unwrap();
    assert_eq!(initial.bytes, history);
    assert!(!initial.resumed);

    let mut file = Counted {
        file,
        bytes_read: 0,
    };
    let meta = file.file.metadata().unwrap();
    assert!(
        read_window(
            &mut file,
            &meta,
            Some(&initial.position),
            None,
            Touched::ReadAgain
        )
        .unwrap()
        .is_none()
    );
    assert!(file.bytes_read <= 512, "read {} bytes", file.bytes_read);
    let fitting = file.bytes_read;

    // A changed file time alone reads the file again, unless the caller takes
    // it as read: then it costs what a fitting place costs.
    let earlier = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1);
    file.file.set_modified(earlier).unwrap();
    let meta = file.file.metadata().unwrap();
    file.bytes_read = 0;
    let taken = read_window(
        &mut file,
        &meta,
        Some(&initial.position),
        None,
        Touched::TakeAsRead,
    )
    .unwrap();
    assert!(taken.is_none());
    assert_eq!(file.bytes_read, fitting);
    let again = read_window(
        &mut file,
        &meta,
        Some(&initial.position),
        None,
        Touched::ReadAgain,
    )
    .unwrap()
    .unwrap();
    assert!(!again.resumed);
    assert_eq!(again.bytes, history);

    let new = b"{\"type\":\"user\"}\n";
    file.file.write_all(new).unwrap();
    file.bytes_read = 0;
    let meta = file.file.metadata().unwrap();
    let append = read_window(
        &mut file,
        &meta,
        Some(&initial.position),
        None,
        Touched::ReadAgain,
    )
    .unwrap()
    .unwrap();
    assert!(append.resumed);
    assert_eq!(append.bytes, new);
    assert!(
        file.bytes_read <= 1024 + new.len(),
        "read {} bytes",
        file.bytes_read
    );

    // A same-inode rewrite with a larger length is still detected when
    // it changes a boundary sample.
    file.file.seek(SeekFrom::Start(0)).unwrap();
    file.file.write_all(b"{}\n").unwrap();
    file.file.seek(SeekFrom::End(0)).unwrap();
    file.file.write_all(new).unwrap();
    let meta = file.file.metadata().unwrap();
    let replay = read_window(
        &mut file,
        &meta,
        Some(&append.position),
        None,
        Touched::ReadAgain,
    )
    .unwrap()
    .unwrap();
    assert!(!replay.resumed);
    assert!(replay.bytes.starts_with(b"{}\n"));
}

#[test]
fn a_limited_read_takes_whole_records_and_the_next_reads_on() {
    let mut file = tempfile::tempfile().unwrap();
    let long = format!("{{\"text\":\"{}\"}}\n", "x".repeat(200));
    let history = format!("{{\"a\":1}}\n{{\"b\":2}}\n{long}{{\"c\":3}}\n{{\"d\":4}}\n");
    file.write_all(history.as_bytes()).unwrap();
    let meta = file.metadata().unwrap();
    let mut read = Vec::new();
    let mut place = None;
    // The limit ends inside the second record, then inside the long one; the
    // long record is read only to its own line break, not to the end of the
    // file, and the next read goes on from the record after it.
    while let Some(window) = read_window(
        &mut file,
        &meta,
        place.as_ref(),
        Some(12),
        Touched::ReadAgain,
    )
    .unwrap()
    {
        assert_eq!(window.resumed, place.is_some());
        assert!(window.bytes.ends_with(b"\n"));
        read.push(String::from_utf8(window.bytes).unwrap());
        place = Some(window.position);
    }
    assert_eq!(
        read,
        vec![
            String::from("{\"a\":1}\n"),
            String::from("{\"b\":2}\n"),
            long.clone(),
            String::from("{\"c\":3}\n"),
            String::from("{\"d\":4}\n"),
        ]
    );

    // With a large tail after the long record, reading the long record neither
    // returns nor reads the rest of the file.
    let mut tailed = Counted {
        file: tempfile::tempfile().unwrap(),
        bytes_read: 0,
    };
    let tail_record = b"{\"after\":true}\n";
    let tail = tail_record.repeat(4096);
    tailed.file.write_all(long.as_bytes()).unwrap();
    tailed.file.write_all(&tail).unwrap();
    let meta = tailed.file.metadata().unwrap();
    let first = read_window(&mut tailed, &meta, None, Some(12), Touched::ReadAgain)
        .unwrap()
        .unwrap();
    assert_eq!(first.bytes, long.as_bytes());
    assert!(
        tailed.bytes_read < tail.len() / 2,
        "read {} bytes past the long record (tail is {} bytes)",
        tailed.bytes_read,
        tail.len()
    );
    let next = read_window(
        &mut tailed,
        &meta,
        Some(&first.position),
        Some(tail_record.len() as u64),
        Touched::ReadAgain,
    )
    .unwrap()
    .unwrap();
    assert!(next.resumed);
    assert_eq!(next.bytes, tail_record);
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "stage a regular file and a symlink to check modified() does not follow a final link"
)]
fn modified_reads_a_regular_file_time_without_following_a_final_link() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("target.jsonl");
    std::fs::write(&target, "{\"type\":\"user\"}\n").unwrap();
    let target_file = File::options().write(true).open(&target).unwrap();
    let earlier = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    target_file.set_modified(earlier).unwrap();
    drop(target_file);

    let link = dir.path().join("link.jsonl");
    std::os::unix::fs::symlink(&target, &link).unwrap();

    let expected = std::fs::symlink_metadata(&target)
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(crate::transcript::modified(&target), Some(expected));
    assert_eq!(crate::transcript::modified(&link), None);
}

/// The head of a file can stay while the text before the saved place changes:
/// the sample of that text is what finds it.
#[test]
fn a_change_just_before_the_place_reads_the_file_again() {
    let mut file = tempfile::tempfile().unwrap();
    let history = b"{\"type\":\"ignored\"}\n".repeat(64);
    file.write_all(&history).unwrap();
    let meta = file.metadata().unwrap();
    let initial = read_window(&mut file, &meta, None, None, Touched::ReadAgain)
        .unwrap()
        .unwrap();

    // The same file, longer, with only its last record before the place
    // rewritten: the first samples of the start still fit.
    let changed = b"{\"type\":\"changed\"}\n";
    let record = history.len() / 64;
    assert_eq!(changed.len(), record);
    file.seek(SeekFrom::Start((history.len() - record) as u64))
        .unwrap();
    file.write_all(changed).unwrap();
    file.write_all(b"{}\n").unwrap();
    let meta = file.metadata().unwrap();
    let again = read_window(
        &mut file,
        &meta,
        Some(&initial.position),
        None,
        Touched::ReadAgain,
    )
    .unwrap()
    .unwrap();
    assert!(!again.resumed);
    assert_eq!(again.bytes.len(), history.len() + 3);
}
