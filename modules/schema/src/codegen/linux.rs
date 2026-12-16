//! Typed GTK child bindings for local Linux modules (LLP 1231.000 D29).
use super::*;
use crate::local::{linux_access, LinuxAccess};
use crate::{ViewDecl, ViewReplayPolicy};

pub(super) fn results(schema: &ModuleSchema, out: &mut String) -> Result<(), String> {
    let mut emitted = BTreeSet::new();
    for op in &schema.operations {
        let TypeRef::Named { name } = &op.result else {
            continue;
        };
        if !emitted.insert(name) {
            continue;
        }
        let shape = schema
            .shapes
            .iter()
            .find(|s| s.name == *name)
            .ok_or_else(|| format!("unsupported Linux result {name}"))?;
        writeln!(
            out,
            "impl From<{name}> for Json {{ fn from(reply: {name}) -> Self {{"
        )
        .unwrap();
        out.push_str("let mut record = Json::Object(Default::default());\n");
        for f in &shape.fields {
            if f.optional
                || !matches!(
                    f.ty,
                    TypeRef::Bool | TypeRef::String { .. } | TypeRef::Float { .. }
                )
            {
                return Err(format!("unsupported Linux result field {name}.{}", f.name));
            }
            writeln!(
                out,
                "record[{:?}] = Json::from(reply.{});",
                f.name,
                snake_ident(&f.name)
            )
            .unwrap();
        }
        out.push_str("record\n} }\n");
    }
    Ok(())
}

#[derive(Default)]
struct Commands {
    variants: String,
    handler: &'static str,
    dispatch: String,
}

fn commands(view: &ViewDecl) -> Result<Commands, String> {
    if view.commands.is_empty() {
        return Ok(Commands::default());
    }
    let mut variants = String::new();
    let mut cases = String::new();
    for cmd in &view.commands {
        if cmd.replay != ViewReplayPolicy::Once {
            return Err(format!("Linux view command {} requires once", cmd.name));
        }
        let variant = pascal_ident(&cmd.name);
        write!(variants, "{variant} {{").unwrap();
        for field in &cmd.args {
            if field.name == "target" {
                return Err("view commands reserve target for the view id".into());
            }
            write!(
                variants,
                "{}: {},",
                snake_ident(&field.name),
                rust_type(&field.ty, false)
            )
            .unwrap();
        }
        variants.push_str("},\n");
        writeln!(
            cases,
            "{:?} if fields.len() == {} => Command::{variant} {{",
            cmd.name,
            cmd.args.len()
        )
        .unwrap();
        arguments_into(&mut cases, &cmd.name, &cmd.args)?;
        cases.push_str("},\n");
    }
    Ok(Commands {
        variants: format!("pub enum Command {{ {variants} }}"),
        handler: "fn command(&mut self, command: Command);",
        dispatch: format!(
            r#"fn dispatch(&mut self, name: &str, fields: &super::Fields) -> Result<(), String> {{
            self.command(match name {{
                {cases}
                _ => return Err("invalid Linux view command".into()),
            }});
            Ok(())
        }}"#
        ),
    })
}

pub(super) fn emit(schema: &ModuleSchema, out: &mut String) -> Result<(), String> {
    let mut registry = String::new();
    for view in &schema.views {
        if !view.grants.is_empty() {
            return Err(format!("Linux view {} cannot use grants", view.name));
        }
        let Commands {
            variants,
            handler,
            dispatch,
        } = commands(view)?;
        let tag = crate::local::view_tag(&schema.package_id, &view.name);
        let module = snake_slug(&view.name);
        let class = pascal_slug(&view.name);
        writeln!(registry, "({tag:?}, {module}::open),").unwrap();
        let mut fields = String::new();
        let mut values = String::new();
        for field in &view.props {
            let ty = match field.ty {
                TypeRef::String { .. } => "String",
                TypeRef::Bool => "bool",
                TypeRef::Float { .. } => "f64",
                _ => return Err(format!("unsupported Linux view property {}", field.name)),
            };
            if field.optional {
                return Err(format!(
                    "optional Linux view property {} is unsupported",
                    field.name
                ));
            }
            let name = snake_ident(&field.name);
            writeln!(fields, "pub {name}: {ty},").unwrap();
            writeln!(values, r#"{name}: props.get({:?}).ok_or("missing {name}")?.parse().map_err(|_| "invalid {name}")?,"#,field.name).unwrap();
        }
        let mut methods = String::new();
        if linux_access(schema)? == LinuxAccess::Camera {
            methods.push_str(
                r#"
        pub fn camera(&self, mode: exact_linux::desktop::camera::Mode,
            mut receive: impl FnMut(Self, exact_linux::desktop::camera::Update) + 'static
        ) -> exact_linux::desktop::camera::Stream {
            self.0.camera(mode, move |events, update| receive(Self(events), update))
        }"#,
            );
        }
        for event in &view.events {
            let (arg, payload) = match event.payload {
                TypeRef::Unit => ("", "None"),
                TypeRef::String { .. } => (", value: String", "Some(value.into())"),
                TypeRef::Bool => (", value: bool", "Some(value.into())"),
                TypeRef::Float { .. } => (", value: f64", "Some(value.into())"),
                _ => return Err(format!("unsupported Linux view event {}", event.name)),
            };
            writeln!(
                methods,
                "pub fn emit_{}(&self{arg}) {{ self.0.emit({:?}, {payload}) }}",
                snake_ident(&event.name),
                event.name
            )
            .unwrap();
        }
        writeln!(
            out,
            r#"pub mod {module} {{
    use exact_linux::desktop::views::{{self, gtk}};
    use super::super::implementation::{class};
    pub struct Props {{
        {fields}
    }}
    #[derive(Clone)]
    pub struct Events(views::Events);
    impl Events {{
        pub fn session(&self) -> &str {{ self.0.session() }}
        {methods}
    }}
    {variants}
    pub trait Implementation {{
        fn new(events: Events) -> Self;
        fn widget(&self) -> gtk::Widget;
        fn update(&mut self, props: Props);
        {handler}
    }}
    impl views::View for {class} {{
        {dispatch}
        fn child(&self) -> gtk::Widget {{ self.widget() }}
        fn apply(&mut self, props: &views::Props) -> Result<(), String> {{
            self.update(Props {{ {values} }});
            Ok(())
        }}
    }}
    pub(super) fn open(events: views::Events) -> Box<dyn views::View> {{
        Box::new({class}::new(Events(events)))
    }}
}}"#
        )
        .unwrap();
    }
    writeln!(
        out,
        "const VIEWS: &[(&str,exact_linux::desktop::views::Factory)] = &[{registry}];"
    )
    .unwrap();
    Ok(())
}

pub(super) fn operations(schema: &ModuleSchema, out: &mut String) -> Result<(), String> {
    let access = linux_access(schema)?;
    let effect = match access {
        LinuxAccess::Plain => "Editor",
        LinuxAccess::ClipboardWrite => "WriteText",
        LinuxAccess::Camera => "RequestCamera",
    };
    let (pool, main): (Vec<_>, Vec<_>) = schema
        .operations
        .iter()
        .partition(|op| op.affinity == ExecutionAffinity::Pool);
    if pool.is_empty() {
        out.push_str("#[derive(Default)] pub(super) struct Provider;\n");
    } else {
        out.push_str("pub(super) use super::implementation::Provider;\n");
    }
    out.push_str("pub trait Operations: Send {\n");
    for op in &pool {
        signature(out, op, None)?;
    }
    out.push_str("}\nimpl Service for Provider {\nfn invoke(&mut self, context:&Context, method:&str, fields:&Fields) -> Result<Json,String> {\nmatch method {\n");
    for op in pool {
        arguments(out, op)?;
        writeln!(out,"}}; args.validate()?; let result = Operations::{}(self,context,args)?; Ok(Json::from(result)) }}",snake_ident(&op.name)).unwrap();
    }
    out.push_str("_=>Err(\"unknown Linux module method\".into()),\n}\n}\n}\n");
    let presenter = if main.is_empty() {
        "None"
    } else {
        writeln!(out, "pub use exact_linux::desktop::editor::{effect};").unwrap();
        out.push_str("\nuse super::implementation::Presenter;\npub trait Presentations {\n");
        for op in &main {
            signature(out, op, Some(access))?;
        }
        out.push_str("}\nfn present(session:&str,method:&str,fields:&Fields) -> Result<exact_linux::desktop::editor::Action,String> {\nmatch method {\n");
        for op in main {
            arguments(out, op)?;
            writeln!(
                out,
                "}}; args.validate()?; Presenter::{}(session,args).map({effect}::encode) }}",
                snake_ident(&op.name)
            )
            .unwrap();
        }
        out.push_str("_=>Err(\"unknown Linux presentation\".into()),\n}\n}\n");
        "Some(present)"
    };
    writeln!(out,"pub const UI: exact_linux::desktop::views::Bindings = exact_linux::desktop::views::Bindings {{ package: {:?}, views: VIEWS, present: {presenter} }};",schema.package_id).unwrap();
    Ok(())
}

fn signature(
    out: &mut String,
    op: &OperationDecl,
    present: Option<LinuxAccess>,
) -> Result<(), String> {
    if !op.grants.is_empty()
        || !matches!(
            op.result,
            TypeRef::Bool
                | TypeRef::String { .. }
                | TypeRef::Float { .. }
                | TypeRef::Unit
                | TypeRef::Named { .. }
        )
    {
        return Err(format!("unsupported Linux operation {}", op.name));
    }
    let mut result = rust_type(&op.result, false);
    let params = if let Some(access) = present {
        result = match access {
            LinuxAccess::Plain => format!("Editor<{result}>"),
            LinuxAccess::ClipboardWrite => "WriteText".into(),
            LinuxAccess::Camera => format!("RequestCamera<{result}>"),
        };
        "session: &str"
    } else {
        "&mut self, context: &Context"
    };
    writeln!(
        out,
        "fn {}({params}, args: {}Args) -> Result<{result}, String>;",
        snake_ident(&op.name),
        pascal_ident(&op.name)
    )
    .unwrap();
    Ok(())
}

fn arguments(out: &mut String, op: &OperationDecl) -> Result<(), String> {
    writeln!(
        out,
        "{:?} => {{ let args = {}Args {{",
        op.name,
        pascal_ident(&op.name)
    )
    .unwrap();
    arguments_into(out, &op.name, &op.args)
}

fn arguments_into(out: &mut String, operation: &str, args: &[FieldDecl]) -> Result<(), String> {
    for field in args {
        let read = match field.ty {
            TypeRef::Bool => "as_bool()",
            TypeRef::Float { .. } => "as_f64()",
            TypeRef::String { .. } => "as_str().map(str::to_owned)",
            _ => {
                return Err(format!(
                    "unsupported Linux argument {}.{}",
                    operation, field.name
                ))
            }
        };
        if field.optional {
            return Err(format!(
                "optional Linux argument {}.{} is unsupported",
                operation, field.name
            ));
        }
        writeln!(
            out,
            "{}: fields.get({:?}).and_then(|v|v.{}).ok_or(\"invalid module field\")?,",
            snake_ident(&field.name),
            field.name,
            read
        )
        .unwrap();
    }

    Ok(())
}
