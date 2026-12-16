use super::api::{CopyLabelArgs, Presentations, WriteText};

pub struct Presenter;

impl Presentations for Presenter {
    fn copy_label(_: &str, args: CopyLabelArgs) -> Result<WriteText, String> {
        Ok(WriteText(args.text))
    }
}
