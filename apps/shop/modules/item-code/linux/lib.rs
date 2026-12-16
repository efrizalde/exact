use super::api::{Context, NormalizeArgs, Operations};

#[derive(Default)]
pub struct Provider;

impl Operations for Provider {
    fn normalize(&mut self, _: &Context, args: NormalizeArgs) -> Result<String, String> {
        Ok(args.value.trim().to_ascii_uppercase())
    }
}
