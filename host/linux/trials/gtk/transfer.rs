//! Local typed link qualification (LLP 1231.000 D21).

#[cfg(target_os = "linux")]
fn main() -> Result<(), String> {
    let plan =
        contract::compile(include_str!("transfer.contract")).map_err(|e| format!("{e:?}"))?;
    let app = exact_linux_api::App {
        id: "org.exact.transfer".into(),
        name: "Exact Transfer".into(),
        dev: false,
        regions: None,
        workspace: None,
        binding: None,
        payload: None,
        world: None,
        images: Default::default(),
        vectors: Default::default(),
    };
    exact_linux::desktop::present(app, plan, false, move |_| Ok(()))
}
#[cfg(not(target_os = "linux"))]
fn main() {}
