#![cfg(windows)]
use exact_windows_password::Element;
use windows::Win32::{Foundation::*, UI::Accessibility::*};
use windows_core::{Interface, Result};

#[test]
fn seeded_value_getter_never_returns_a_string() -> Result<()> {
    let field = Element::new(HWND::default(), "Passphrase".into());
    let provider = field.provider();
    unsafe {
        assert!(bool::try_from(
            &provider.GetPropertyValue(UIA_IsPasswordPropertyId)?
        )?);
        let value: IValueProvider = provider.GetPatternProvider(UIA_ValuePatternId)?.cast()?;
        assert_eq!(value.Value().err().unwrap().code(), E_ACCESSDENIED);
        assert_eq!(
            provider
                .GetPropertyValue(UIA_ValueValuePropertyId)
                .err()
                .unwrap()
                .code(),
            E_ACCESSDENIED
        );
        assert!(provider.GetPatternProvider(UIA_TextPatternId).is_err());
    }
    Ok(())
}
