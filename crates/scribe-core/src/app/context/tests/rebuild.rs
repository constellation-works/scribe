use crate::app::context::rebuild::{Checkpoint, on_checkpoint};
use crate::app::context::{Command, Outcome, exec};
use crate::composition::Context;
use crate::message::NewMessage;
use crate::{Redactor, Speaker, Store};

fn put(root: &std::path::Path, text: &str) {
    Store::open(root)
        .write(|tx| {
            tx.messages().put(
                &[NewMessage {
                    session: "s-1".parse().unwrap(),
                    message: "one".to_owned(),
                    role: Speaker::User,
                    at: time::OffsetDateTime::UNIX_EPOCH,
                    source_order: None,
                    text: text.to_owned(),
                }],
                &Redactor::default(),
            )
        })
        .unwrap();
}

#[test]
fn interrupted_stage_resumes_and_changed_sources_are_refused() {
    for point in [Checkpoint::Prepared, Checkpoint::Staged] {
        let dir = crate::testing::private_tempdir();
        let root = dir.path().to_path_buf();
        put(&root, "ORB-1");
        let ctx = Context::at(root.clone(), None);
        on_checkpoint(point, move || {
            std::thread::spawn(move || put(&root, "ORB-2"))
                .join()
                .unwrap();
        });
        let error = exec(&ctx, Command::Rebuild(None)).unwrap_err();
        assert_eq!(error.code(), "catalog_input");
    }

    let dir = crate::testing::private_tempdir();
    let root = dir.path().to_path_buf();
    put(&root, "ORB-1");
    let ctx = Context::at(root.clone(), None);
    on_checkpoint(Checkpoint::Staged, || panic!("interrupted"));
    let interrupted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        exec(&ctx, Command::Rebuild(None))
    }));
    assert!(interrupted.is_err());
    let ctx = Context::at(root, None);
    assert!(matches!(
        exec(&ctx, Command::Rebuild(None)).unwrap(),
        Outcome::Rebuilt { resumed: true, .. }
    ));
}
