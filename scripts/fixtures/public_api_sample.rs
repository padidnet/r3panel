// Fixture for scripts/public_api.py --self-test. Not compiled.
//
// It exercises enum variants (plain, attributed, tuple, struct and
// discriminant) and every trait item kind, including nested items in a default
// method body that must not appear in the snapshot.

pub trait SampleTrait {
    type Item;
    type Output<'a>: Copy where Self: 'a;
    const MAX: usize;
    const DEFAULT: usize = 4;

    fn required(&self, value: u32) -> u32;
    async fn later(&mut self);
    unsafe fn danger();
    const fn value() -> u8 { 1 }

    fn provided(&self) {
        type Hidden = u8;
        const HIDDEN: u8 = 1;
        fn nested() {}
    }
}

pub enum SampleEnum {
    Unit,
    #[cfg(feature = "sample")]
    Tuple(u32, Option<u8>),
    Struct { value: u8 },
    Discriminant = 7,
}
