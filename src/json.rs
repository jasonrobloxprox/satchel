//! Just enough JSON to read Scoop's manifests without starting PowerShell.
#[derive(Debug, PartialEq)]
pub enum J { Str(String), Obj(Vec<(String, J)>), Arr(Vec<J>), Bool(bool), Other }

impl J {
    pub fn get(&self, k: &str) -> Option<&J> {
        if let J::Obj(v) = self { v.iter().find(|(n, _)| n == k).map(|(_, j)| j) } else { None }
    }
    pub fn str(&self, k: &str) -> Option<&str> {
        if let Some(J::Str(s)) = self.get(k) { Some(s) } else { None }
    }
}

struct P<'a> { b: &'a [u8], i: usize }

pub fn parse(s: &str) -> Option<J> {
    P { b: s.trim_start_matches('\u{feff}').as_bytes(), i: 0 }.value(0)
}

impl P<'_> {
    fn ws(&mut self) -> Option<u8> {
        while self.b.get(self.i)?.is_ascii_whitespace() { self.i += 1 }
        Some(self.b[self.i])
    }
    fn eat(&mut self, c: u8) -> Option<()> { (self.ws()? == c).then(|| self.i += 1) }
    fn value(&mut self, depth: u32) -> Option<J> {
        if depth > 64 { return None }
        match self.ws()? {
            b'"' => self.string().map(J::Str),
            b'{' => {
                self.i += 1;
                let mut v = Vec::new();
                if self.ws()? == b'}' { self.i += 1; return Some(J::Obj(v)) }
                loop {
                    self.ws()?;
                    let k = self.string()?;
                    self.eat(b':')?;
                    v.push((k, self.value(depth + 1)?));
                    if self.ws()? == b',' { self.i += 1 } else { self.eat(b'}')?; return Some(J::Obj(v)) }
                }
            }
            b'[' => {
                self.i += 1;
                let mut v = Vec::new();
                if self.ws()? == b']' { self.i += 1; return Some(J::Arr(v)) }
                loop {
                    v.push(self.value(depth + 1)?);
                    if self.ws()? == b',' { self.i += 1 } else { self.eat(b']')?; return Some(J::Arr(v)) }
                }
            }
            _ => {
                let from = self.i;
                while self.b.get(self.i).is_some_and(|c| c.is_ascii_alphanumeric() || b"+-.".contains(c)) { self.i += 1 }
                match &self.b[from..self.i] { b"" => None, b"true" => Some(J::Bool(true)), b"false" => Some(J::Bool(false)), _ => Some(J::Other) }
            }
        }
    }
    fn string(&mut self) -> Option<String> {
        self.eat(b'"')?;
        let mut out = Vec::new();
        loop {
            let c = *self.b.get(self.i)?;
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(out).ok(),
                b'\\' => {
                    let e = *self.b.get(self.i)?;
                    self.i += 1;
                    let ch = match e {
                        b'n' => '\n', b't' => '\t', b'r' => '\r', b'b' | b'f' => ' ',
                        b'u' => {
                            let mut u = self.hex()?;
                            if (0xD800..0xDC00).contains(&u) && self.b.get(self.i..self.i + 2) == Some(b"\\u") {
                                self.i += 2;
                                u = 0x10000 + ((u - 0xD800) << 10) + self.hex()?.checked_sub(0xDC00)?;
                            }
                            char::from_u32(u).unwrap_or('\u{fffd}')
                        }
                        other => other as char,
                    };
                    out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
                }
                _ => out.push(c),
            }
        }
    }
    fn hex(&mut self) -> Option<u32> {
        let h = std::str::from_utf8(self.b.get(self.i..self.i + 4)?).ok()?;
        self.i += 4;
        u32::from_str_radix(h, 16).ok()
    }
}
