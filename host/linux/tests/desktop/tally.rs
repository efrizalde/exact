use exact_engine_api::Reply;
use exact_plan::Value;
use std::path::PathBuf;

pub struct Store(PathBuf);

impl Store {
    pub fn open(root: PathBuf) -> Result<Self, String> {
        std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        Ok(Self(root.join("visits")))
    }

    pub fn call(&mut self, source: &str, args: &[u8]) -> Reply {
        assert_eq!(source, "visitCount");
        assert_eq!(Value::from_bytes(args).unwrap(), Value::list(vec![]));
        let visits = std::fs::read_to_string(&self.0)
            .map(|s| s.parse::<u32>().unwrap())
            .unwrap_or(0)
            + 1;
        std::fs::write(&self.0, visits.to_string()).unwrap();
        Reply::Called(Ok(Value::Number(visits.into()).to_bytes()))
    }
}
