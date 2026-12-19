//! Generated Format-7 sparse-directory body reader for `EXCL` collection envelopes (`LLP 1248` D4).

use super::{
    named, word, Declaration, Error, Refusal, ACTIONS, ACTIONS_BODY, COLLECTION_EACH, FIELDS,
    FIELDS_TY, HEADER_SLOT_BITS, LIST_NODE, MUTATIONS, MUTATIONS_SLOT, NODES, NODES_NODE_TYPE,
    OPT_HEADER_STRINGS, REGIONS, REGIONS_KIND, REGIONS_PARENT, ROW_WIDTHS, SLOTS, SLOTS_OWNER,
    TYPES, TYPES_FIELDS, TYPES_KIND, WRITES, WRITES_SLOT,
};
use crate::bytes::Reader;
use crate::{
    table_id, FieldsId, PlanError, RegionKind, SlotsId, TypeKind, FORMAT_DIGEST, FORMAT_VERSION,
    HEADER_COMPILER_IDENTITY, HEADER_EXT_FEATURES, MAX_TABLE_ROWS,
};
use alloc::collections::BTreeMap as HashMap;

/// Inspect only the Format-7 sparse rows needed to resolve declaration references
/// and locate `REGIONS` for guard rewriting (`LLP 1248` D4). The ordinary decoder
/// still reads and validates the entire normalized body under `BASE_MASK`.
pub(super) struct Body<'a> {
    tables: [&'a [u8]; ROW_WIDTHS.len()],
    header_slots: [u32; HEADER_SLOT_BITS.len()],
    pub(super) code: &'a [u8],
    regions_at: usize,
}

impl<'a> Body<'a> {
    pub(super) fn read(bytes: &'a [u8]) -> Result<Self, PlanError> {
        let mut reader = Reader::new(bytes);
        if reader.bytes(4)? != crate::MAGIC {
            return Err(PlanError::BadMagic);
        }
        let version = reader.u32()?;
        if version != FORMAT_VERSION {
            return Err(PlanError::UnsupportedVersion(version));
        }
        let digest = reader.u64()?;
        if digest != FORMAT_DIGEST {
            return Err(PlanError::FormatDigestMismatch {
                expected: FORMAT_DIGEST,
                actual: digest,
            });
        }
        reader.bytes(8)?; // Kernel schema digest.
        let app_id_len = reader.count()?;
        reader.bytes(app_id_len)?;
        let header_mask = reader.u8()?;
        let allowed_mask: u8 = ((1u8 << OPT_HEADER_STRINGS.len()) - 1)
            | HEADER_EXT_FEATURES
            | HEADER_COMPILER_IDENTITY;
        if (header_mask & !allowed_mask) != 0 {
            return Err(PlanError::BadReference {
                table: "header",
                row: 0,
                field: "header_mask",
            });
        }
        let mut header_slots = [u32::MAX; HEADER_SLOT_BITS.len()];
        for (bit, &string) in OPT_HEADER_STRINGS.iter().enumerate() {
            if (header_mask & (1u8 << bit)) == 0 {
                continue;
            }
            let len = if string { reader.count()? } else { 4 };
            let field = reader.bytes(len)?;
            if let Ok(slot) = HEADER_SLOT_BITS.binary_search(&bit) {
                header_slots[slot] = word(field, 0);
            }
        }
        if (header_mask & HEADER_EXT_FEATURES) != 0 {
            let lo = reader.u64()? as u128;
            let hi = reader.u64()? as u128;
            let req_tables = lo | (hi << 64);
            let forbidden = req_tables & !table_id::BASE_MASK;
            if forbidden != 0 {
                let id = forbidden.trailing_zeros() as u8;
                return Err(PlanError::UnadmittedTable {
                    id,
                    table: table_id::name(id),
                });
            }
            let opt_count = reader.u8()? as usize;
            if opt_count == 0 || opt_count > 128 {
                return Err(PlanError::BadCount(opt_count as u32));
            }
            for _ in 0..opt_count {
                let tid = reader.u8()?;
                let dig = reader.u64()?;
                if (tid as usize) >= table_id::COUNT {
                    return Err(PlanError::UnadmittedTable {
                        id: tid,
                        table: "unknown",
                    });
                }
                let bit = 1u128 << tid;
                if (table_id::BASE_MASK & bit) == 0 {
                    return Err(PlanError::UnadmittedTable {
                        id: tid,
                        table: table_id::name(tid),
                    });
                }
                let expected = table_id::table_digest(tid);
                if dig != expected {
                    return Err(PlanError::TableDigestMismatch {
                        table: table_id::name(tid),
                        expected,
                        actual: dig,
                    });
                }
            }
        }
        if (header_mask & HEADER_COMPILER_IDENTITY) != 0 {
            reader.bytes(8)?;
        }
        let pool_mask = reader.u8()?;
        if (pool_mask & !0x07) != 0 {
            return Err(PlanError::BadReference {
                table: "header",
                row: 0,
                field: "pool_mask",
            });
        }
        if (pool_mask & 1) != 0 {
            for _ in 0..reader.count()? {
                let len = reader.count()?;
                reader.bytes(len)?;
            }
        }
        let code = if (pool_mask & 2) != 0 {
            let n = reader.count()?;
            reader.bytes(n)?
        } else {
            &[]
        };
        if (pool_mask & 4) != 0 {
            let data_len = reader.count()?;
            reader.bytes(data_len)?;
        }

        let table_count = reader.u8()? as usize;
        if table_count > 128 {
            return Err(PlanError::BadCount(table_count as u32));
        }
        let mut dir = [(0u8, 0u32); 128];
        let mut prev_id: Option<u8> = None;
        for slot in &mut dir[..table_count] {
            let entry = reader.u32()?;
            let id = (entry >> 24) as u8;
            let count = entry & MAX_TABLE_ROWS;
            if id >= 128 || (id as usize) >= table_id::COUNT {
                return Err(PlanError::UnadmittedTable {
                    id,
                    table: "unknown",
                });
            }
            if count == 0 {
                return Err(PlanError::BadCount(0));
            }
            if let Some(prev) = prev_id {
                if id <= prev {
                    return Err(PlanError::BadReference {
                        table: "directory",
                        row: id as u32,
                        field: "table_id",
                    });
                }
            }
            prev_id = Some(id);
            if (table_id::BASE_MASK & (1u128 << id)) == 0 {
                return Err(PlanError::UnadmittedTable {
                    id,
                    table: table_id::name(id),
                });
            }
            *slot = (id, count);
        }

        let mut tables = [&[][..]; ROW_WIDTHS.len()];
        let mut regions_at = 0;
        for &(id, count) in &dir[..table_count] {
            let index = id as usize;
            if index > NODES {
                break;
            }
            if index == REGIONS {
                regions_at = reader.position();
            }
            let len = (count as usize)
                .checked_mul(ROW_WIDTHS[index])
                .ok_or(PlanError::BadCount(count))?;
            tables[index] = reader.bytes(len)?;
        }
        Ok(Self {
            tables,
            header_slots,
            code,
            regions_at,
        })
    }

    fn row(&self, table: usize, id: u32) -> Option<&[u8]> {
        let width = ROW_WIDTHS[table];
        let index = id as usize;
        (index < self.tables[table].len() / width)
            .then(|| &self.tables[table][index * width..][..width])
    }

    pub(super) fn check<const EXTENDED: bool, const PROJECTED: bool>(
        &self,
        decl: &Declaration,
        expected_kind: u8,
    ) -> Result<usize, Error> {
        let bad = |reason| named(&decl.name, reason);
        let shape = self
            .row(TYPES, decl.shape.0)
            .ok_or_else(|| bad(Refusal::Shape))?;
        if shape[TYPES_KIND] != TypeKind::Record as u8 {
            return Err(bad(Refusal::Shape));
        }
        let first_field = word(shape, TYPES_FIELDS);
        let field_count = word(shape, TYPES_FIELDS + 4);
        let key_ok = |id: FieldsId| {
            id.0.checked_sub(first_field)
                .is_some_and(|i| i < field_count)
                && self
                    .row(FIELDS, id.0)
                    .and_then(|k| self.row(TYPES, word(k, FIELDS_TY)))
                    .is_some_and(|ty| {
                        let num = decl.served.is_some() && ty[TYPES_KIND] == TypeKind::Number as u8;
                        (ty[TYPES_KIND] == TypeKind::String as u8 || num)
                            && word(ty, TYPES_FIELDS + 4) == 0
                    })
        };
        if !key_ok(decl.key)
            || EXTENDED
                && decl
                    .served
                    .as_ref()
                    .and_then(|s| s.second_key)
                    .is_some_and(|s| s == decl.key || !key_ok(s))
        {
            return Err(bad(Refusal::Key));
        }
        let projected = if PROJECTED {
            decl.projected_order()
        } else {
            None
        };
        if let Some((field, _)) = projected {
            let ty = self
                .row(FIELDS, field.0)
                .and_then(|row| self.row(TYPES, word(row, FIELDS_TY)));
            if !field.0.checked_sub(first_field).is_some_and(|i| {
                i < field_count
                    && decl
                        .entities
                        .get(i as usize)
                        .is_some_and(alloc::string::String::is_empty)
            }) || !ty.is_some_and(|ty| {
                [TypeKind::String as u8, TypeKind::Number as u8].contains(&ty[TYPES_KIND])
                    && word(ty, TYPES_FIELDS + 4) == 0
            }) {
                return Err(bad(Refusal::Order));
            }
        }
        let region = self
            .row(REGIONS, decl.region.0)
            .ok_or_else(|| bad(Refusal::Region))?;
        let parent = word(region, REGIONS_PARENT);
        let kind = region[REGIONS_KIND];
        if (kind != RegionKind::Each as u8 && kind != COLLECTION_EACH)
            || !self
                .row(NODES, parent)
                .is_some_and(|node| node[NODES_NODE_TYPE] == LIST_NODE)
        {
            return Err(bad(Refusal::Region));
        }
        if kind != expected_kind {
            return Err(bad(Refusal::BodyGuard));
        }
        let root_slot = |id: SlotsId| {
            self.row(SLOTS, id.0)
                .is_some_and(|row| word(row, SLOTS_OWNER) == u32::MAX)
        };
        let mut statuses = HashMap::new();
        for id in [decl.pending, decl.current, decl.failure] {
            if !root_slot(id) || statuses.insert(id, None).is_some() {
                return Err(bad(Refusal::StatusSlot));
            }
        }
        for site in &decl.sites {
            let action = self
                .row(ACTIONS, site.action.0)
                .ok_or_else(|| bad(Refusal::Action))?;
            if site.statement_offset >= word(action, ACTIONS_BODY + 4) {
                return Err(bad(Refusal::Statement));
            }
            if site.argument.len == 0
                || u64::from(site.argument.offset) + u64::from(site.argument.len)
                    > self.code.len() as u64
            {
                return Err(bad(Refusal::Argument));
            }
            match (site.result, site.pending) {
                (None, None) => {}
                (Some(result), Some(pending)) if result != pending => {
                    let pair = Some((result, pending, site.operation));
                    for id in [result, pending] {
                        if !root_slot(id)
                            || statuses.insert(id, pair).is_some_and(|old| old != pair)
                        {
                            return Err(bad(Refusal::ResultSlot));
                        }
                    }
                }
                _ => return Err(bad(Refusal::ResultSlot)),
            }
        }
        if statuses.len() > 3 {
            let slot_rows = [(MUTATIONS, MUTATIONS_SLOT), (WRITES, WRITES_SLOT)]
                .into_iter()
                .flat_map(|(table, field)| {
                    self.tables[table]
                        .chunks_exact(ROW_WIDTHS[table])
                        .map(move |row| word(row, field))
                });
            if self
                .header_slots
                .into_iter()
                .chain(slot_rows)
                .any(|id| statuses.get(&SlotsId(id)).is_some_and(Option::is_some))
            {
                return Err(bad(Refusal::ResultSlot));
            }
        }
        Ok(self.regions_at + decl.region.0 as usize * ROW_WIDTHS[REGIONS] + REGIONS_KIND)
    }
}
