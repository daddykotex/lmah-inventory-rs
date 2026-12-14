// `sqlx::migrate!` embeds ./migrations at compile time; make sure adding or
// editing a migration triggers a rebuild.
fn main() {
    println!("cargo:rerun-if-changed=migrations");
}
