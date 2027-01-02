//! How messages between the server and plugins are written.

#[derive(Default)]
pub struct Pack(pub Vec<u8>);

pub struct Unpack<'a>(pub &'a [u8]);

impl<'a> Unpack<'a> {
    pub fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
}

pub trait Wire: Sized {
    fn write(&self, p: &mut Pack);
    /// Nothing if the message is no such thing.
    fn read(r: &mut Unpack) -> Option<Self>;

    fn packed(&self) -> Vec<u8> {
        let mut p = Pack::default();
        self.write(&mut p);
        p.0
    }

    fn unpacked(data: &[u8]) -> Option<Self> {
        let mut r = Unpack(data);
        Self::read(&mut r).filter(|_| r.0.is_empty())
    }
}

macro_rules! numbers {
    ($($t:ty)*) => { $(impl Wire for $t {
        fn write(&self, p: &mut Pack) {
            p.0.extend(self.to_le_bytes());
        }
        fn read(r: &mut Unpack) -> Option<Self> {
            Some(<$t>::from_le_bytes(r.take(size_of::<$t>())?.try_into().ok()?))
        }
    })* };
}
numbers!(u8 i32 u32 i64 u128 f64);

impl Wire for bool {
    fn write(&self, p: &mut Pack) {
        p.0.push(*self as u8);
    }
    fn read(r: &mut Unpack) -> Option<Self> {
        Some(u8::read(r)? != 0)
    }
}

impl Wire for () {
    fn write(&self, _: &mut Pack) {}
    fn read(_: &mut Unpack) -> Option<Self> {
        Some(())
    }
}

impl Wire for String {
    fn write(&self, p: &mut Pack) {
        (self.len() as u32).write(p);
        p.0.extend(self.as_bytes());
    }
    fn read(r: &mut Unpack) -> Option<Self> {
        let n = u32::read(r)? as usize;
        String::from_utf8(r.take(n)?.to_vec()).ok()
    }
}

impl<T: Wire> Wire for Vec<T> {
    fn write(&self, p: &mut Pack) {
        (self.len() as u32).write(p);
        self.iter().for_each(|x| x.write(p));
    }
    fn read(r: &mut Unpack) -> Option<Self> {
        // The length is not believed before the content is there.
        (0..u32::read(r)?).map(|_| T::read(r)).collect()
    }
}

impl<T: Wire> Wire for Option<T> {
    fn write(&self, p: &mut Pack) {
        self.is_some().write(p);
        self.iter().for_each(|x| x.write(p));
    }
    fn read(r: &mut Unpack) -> Option<Self> {
        Some(if bool::read(r)? { Some(T::read(r)?) } else { None })
    }
}

impl<T: Wire, E: Wire> Wire for Result<T, E> {
    fn write(&self, p: &mut Pack) {
        self.is_ok().write(p);
        match self {
            Ok(x) => x.write(p),
            Err(x) => x.write(p),
        }
    }
    fn read(r: &mut Unpack) -> Option<Self> {
        Some(if bool::read(r)? { Ok(T::read(r)?) } else { Err(E::read(r)?) })
    }
}

/// Defines messages together with how they are written.
macro_rules! messages {
    () => {};
    ($(#[$m:meta])* pub struct $n:ident { $(pub $f:ident: $t:ty),* } $($rest:tt)*) => {
        $(#[$m])* #[derive(Clone, Debug, PartialEq)]
        pub struct $n { $(pub $f: $t),* }
        impl Wire for $n {
            fn write(&self, p: &mut Pack) { $(self.$f.write(p);)* }
            fn read(r: &mut Unpack) -> Option<Self> { Some(Self { $($f: <$t>::read(r)?),* }) }
        }
        messages! { $($rest)* }
    };
    ($(#[$m:meta])* pub enum $n:ident { $($(#[$vm:meta])* $v:ident $(($($t:ty),*))?),* } $($rest:tt)*) => {
        $(#[$m])* #[derive(Clone, Debug, PartialEq)]
        pub enum $n { $($(#[$vm])* $v $(($($t),*))?),* }
        messages! { @enum $n [] [$($v $(($($t),*))?,)*] }
        messages! { $($rest)* }
    };
    // Every variant is written as its name's place in the list, found with a second, plain enum.
    (@enum $n:ident [] [$($v:ident $(($($t:ty),*))?,)*]) => {
        const _: () = {
            #[repr(u8)] #[derive(Clone, Copy)] enum Which { $($v),* }
            impl Wire for $n {
                #[allow(non_snake_case, unused_variables)]
                fn write(&self, p: &mut Pack) { $(messages! { @write self p $n $v $(($($t),*))? })* }
                fn read(r: &mut Unpack) -> Option<Self> {
                    let i = u8::read(r)?;
                    $(if i == Which::$v as u8 { return Some($n::$v $(($(<$t>::read(r)?),*))?); })*
                    None
                }
            }
        };
    };
    (@write $s:ident $p:ident $n:ident $v:ident) => { if let $n::$v = $s { $p.0.push(Which::$v as u8); } };
    (@write $s:ident $p:ident $n:ident $v:ident ($a:ty)) => { if let $n::$v(a) = $s { $p.0.push(Which::$v as u8); a.write($p); } };
    (@write $s:ident $p:ident $n:ident $v:ident ($a:ty, $b:ty)) => { if let $n::$v(a, b) = $s { $p.0.push(Which::$v as u8); a.write($p); b.write($p); } };
    (@write $s:ident $p:ident $n:ident $v:ident ($a:ty, $b:ty, $c:ty)) => { if let $n::$v(a, b, c) = $s { $p.0.push(Which::$v as u8); a.write($p); b.write($p); c.write($p); } };
    (@write $s:ident $p:ident $n:ident $v:ident ($a:ty, $b:ty, $c:ty, $d:ty)) => { if let $n::$v(a, b, c, d) = $s { $p.0.push(Which::$v as u8); a.write($p); b.write($p); c.write($p); d.write($p); } };
    (@write $s:ident $p:ident $n:ident $v:ident ($a:ty, $b:ty, $c:ty, $d:ty, $e:ty)) => { if let $n::$v(a, b, c, d, e) = $s { $p.0.push(Which::$v as u8); a.write($p); b.write($p); c.write($p); d.write($p); e.write($p); } };
}
pub(crate) use messages;

#[test]
fn there_and_back() {
    use crate::*;
    let spot = Spot { world: "overworld".into(), x: 0.5, y: -60.0, z: 1e9, yaw: 90.0, pitch: 0.0 };
    for a in [Ask::Online, Ask::Set(Owner::Player(7), "a".into(), Some(vec![1, 2])), Ask::Get(Owner::Server, "ü".into()), Ask::Send(u128::MAX, spot, "x".into(), true), Ask::BlockAt("the_end".into(), -1, 2, 3)] {
        let data = a.packed();
        assert_eq!(Ask::unpacked(&data), Some(a));
        assert!((0..data.len()).all(|n| Ask::unpacked(&data[..n]).is_none()));
    }
    // A length that cannot be true takes neither memory nor time.
    assert_eq!(Vec::<String>::unpacked(&[255; 4]), None);
}
