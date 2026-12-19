use super::*;

impl Plan {
    /// The private action for an accepted failure (LLP 1172.013 E11).
    pub fn failure_action(&self, index: usize) -> Option<ActionsId> {
        self.mutation_failures
            .binary_search_by_key(&index, |row| row.mutation.0 as usize)
            .ok()
            .map(|i| self.mutation_failures[i].action)
    }

    pub(crate) fn validate_mutation_failures(&self) -> Result<(), PlanError> {
        let mut previous = None;
        for (i, row) in self.mutation_failures.iter().enumerate() {
            let bad = |field| PlanError::BadReference {
                table: "mutation_failures",
                row: i as u32,
                field,
            };
            if previous.is_some_and(|id| id >= row.mutation.0) {
                return Err(bad("mutation"));
            }
            previous = Some(row.mutation.0);
            let params = self.action(row.action).params;
            if params.len != 1 {
                return Err(bad("action"));
            }
            let ty = self.type_(self.param(ParamsId(params.start)).ty);
            if ty.kind != TypeKind::Record
                || ty.fields.len != 3
                || ty
                    .fields
                    .iter()
                    .zip(["code", "message", "reason"])
                    .any(|(id, name)| {
                        let field = self.field(id);
                        self.str(field.name) != name
                            || self.type_(field.ty).kind != TypeKind::String
                    })
            {
                return Err(bad("action"));
            }
        }
        Ok(())
    }
}
