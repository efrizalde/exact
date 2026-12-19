include!("tool.rs");

#[cfg(test)]
mod delivery_fixture;
#[cfg(test)]
mod delivery_tests;
#[cfg(test)]
mod game_tests;
#[cfg(test)]
mod hybrid_verify_ibc_tests;
#[cfg(test)]
mod hybrid_verify_tests;
#[cfg(test)]
mod hybrid_verify_vectors_tests;
#[cfg(test)]
#[path = "../tests/fixtures/modules.rs"]
mod modules_fixture;
#[cfg(test)]
mod native_views_tests;
#[cfg(test)]
mod sdk_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod world_table_tests;
