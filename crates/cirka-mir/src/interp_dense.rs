//! The runtime functions of the dense arrays in the interpreter and the VM
//! (19-dense-simd.md §8.7): the `DENSE` object as `Payload::Dense`, and
//! every `cirka_dense_*` function by name, computed with the scalar
//! kernels of `cirka-kernels` (bit for bit the native scalar path).
//!
//! Each function checks its arguments as the runtime's entry point does and
//! in the same order (`cirka_kernels::check`): the objects, the checks of
//! `cirka_kernels::check`, that the output is writable, that it overlaps no
//! input, a null C address. A failure gives the runtime's message
//! (`dense: ...`), an exception where the program catches them. It
//! allocates and frees as the runtime does: one object per new array or
//! copy, and `cirka_dense_unique` consumes its argument.

use super::{Exit, Interp, OUT_OF_MEMORY, Payload, R, Val, fault};
use crate::ir::kind;
use cirka_kernels::check::{self, Arr, MAP_ADD, MAP_AXPY, MAP_MUL, MAP_SCALE, Range};
use cirka_kernels::{ElemKind, KernelError, elem, kernels};

/// The message of a write to an array that is not writable or overlaps an
/// input (the runtime's `dense: aliased output`).
const ALIASED_OUTPUT: &str = "dense: aliased output";

fn fail<T>(e: KernelError) -> R<T> {
    Err(Exit::Panic(e.message().into()))
}

fn aliased<T>() -> R<T> {
    Err(Exit::Panic(ALIASED_OUTPUT.into()))
}

/// `r` as the interpreter's result: the runtime's message on an error.
fn checked<T>(r: Result<T, KernelError>) -> R<T> {
    r.or_else(fail)
}

/// The size of the object of an array with `bytes` data bytes, as the
/// runtime allocates it (19-dense-simd.md §5.2).
fn object_size(bytes: usize) -> usize {
    (96 + bytes).next_multiple_of(8)
}

/// `n` zero bytes, or the machine's out-of-memory fault (natively: `out of
/// memory`, exit status 2).
fn zeroed(n: usize) -> R<Vec<u8>> {
    let mut v = Vec::new();
    if v.try_reserve_exact(n).is_err() {
        return fault(OUT_OF_MEMORY);
    }
    v.resize(n, 0);
    Ok(v)
}

impl Interp<'_> {
    /// The dense array `v`: its slot and what its header says
    /// (`dense: wrong element type` for another value, as natively).
    fn dense_of(&self, v: Val) -> R<(u32, Arr)> {
        if let Val::P(p) = v
            && let Payload::Dense { code, data } = &self.obj(p)?.payload
            && let Some(kind) = ElemKind::from_code(*code)
        {
            let n = kind.elems_for_bytes(data.len()).unwrap_or(0);
            return Ok((
                p,
                Arr {
                    kind,
                    n,
                    bytes: data.len(),
                },
            ));
        }
        fail(KernelError::WrongElem)
    }

    /// The data of the dense array in slot `p` (checked by `dense_of`).
    fn dense_data(&self, p: u32) -> &[u8] {
        match &self.heap[p as usize].payload {
            Payload::Dense { data, .. } => data.as_slice(),
            _ => &[],
        }
    }

    /// The data of the dense array in slot `p`, to write.
    fn dense_data_mut(&mut self, p: u32) -> &mut [u8] {
        match &mut self.heap[p as usize].payload {
            Payload::Dense { data, .. } => data.as_mut_slice(),
            _ => &mut [],
        }
    }

    /// The bytes of `r` of the dense array in slot `p`, copied (the input
    /// of a kernel whose output is checked not to overlap it).
    fn dense_input(&self, p: u32, r: Range) -> Vec<u8> {
        r.of(self.dense_data(p)).to_vec()
    }

    /// `dense: aliased output` unless the array in slot `p` may be written
    /// in place: its count is 1 (its storage is always inside).
    fn dense_writable(&self, p: u32) -> R<()> {
        if self.heap[p as usize].rc == 1 {
            Ok(())
        } else {
            aliased()
        }
    }

    /// `dense: aliased output` if the output range `out` of the array in
    /// slot `po` overlaps an input range of the same array.
    fn dense_disjoint(po: u32, out: Range, inputs: &[(u32, Range)]) -> R<()> {
        if inputs.iter().any(|&(p, r)| p == po && r.overlaps(out)) {
            aliased()
        } else {
            Ok(())
        }
    }

    /// A new dense array of `kind` with `data` (one allocation).
    fn new_dense(&mut self, kind: ElemKind, data: Vec<u8>) -> Val {
        let size = object_size(data.len());
        let code = kind.code();
        Val::P(self.alloc(
            kind::DENSE,
            u32::from(code),
            Vec::new(),
            Payload::Dense { code, data },
            size,
        ))
    }

    /// The bytes of the byte string `v` (`dense: wrong element type` for
    /// another value, as natively).
    fn dense_bytes_arg(&self, v: Val) -> R<Vec<u8>> {
        if let Val::P(p) = v
            && let Payload::Bytes(b) = &self.obj(p)?.payload
        {
            return Ok(b.clone());
        }
        fail(KernelError::WrongElem)
    }

    /// The runtime function `name` of the dense arrays, if it is one.
    pub(super) fn dense_extern(&mut self, name: &str, a: &[Val]) -> Option<R<Val>> {
        let i = |k: usize| a[k].int();
        let f = |k: usize| a[k].float();
        Some(match name {
            "cirka_dense_new" => (|| {
                let (kind, _, bytes) = checked(check::new(i(0), i(1)))?;
                let data = zeroed(bytes)?;
                Ok(self.new_dense(kind, data))
            })(),
            "cirka_dense_len" => self.dense_of(a[0]).map(|(_, d)| Val::I(d.n as i64)),
            "cirka_dense_bytes" => self.dense_of(a[0]).map(|(_, d)| Val::I(d.bytes as i64)),
            "cirka_dense_code" => self
                .dense_of(a[0])
                .map(|(_, d)| Val::I(i64::from(d.kind.code()))),
            "cirka_dense_unique" => self.dense_unique(a[0]),
            "cirka_dense_copy" => (|| {
                let (p, d) = self.dense_of(a[0])?;
                let data = self.dense_data(p).to_vec();
                Ok(self.new_dense(d.kind, data))
            })(),
            "cirka_dense_writable" => Ok(Val::I(match self.dense_of(a[0]) {
                Ok((p, _)) => i64::from(self.heap[p as usize].rc == 1),
                Err(_) => 0,
            })),
            "cirka_dense_get_f" => (|| {
                let (p, d) = self.dense_of(a[0])?;
                let k = checked(check::float_elem(&d, i(1), false))?;
                checked(elem::get_float(d.kind, self.dense_data(p), k)).map(Val::F)
            })(),
            "cirka_dense_get_i" => (|| {
                let (p, d) = self.dense_of(a[0])?;
                let k = checked(check::int_elem(&d, i(1)))?;
                checked(elem::get_int(d.kind, self.dense_data(p), k)).map(Val::I)
            })(),
            "cirka_dense_set_f" => (|| {
                let (p, d) = self.dense_of(a[0])?;
                let k = checked(check::float_elem(&d, i(1), true))?;
                self.dense_writable(p)?;
                checked(elem::set_float(d.kind, self.dense_data_mut(p), k, f(2)))?;
                Ok(Val::I(0))
            })(),
            "cirka_dense_set_i" => (|| {
                let (p, d) = self.dense_of(a[0])?;
                let k = checked(check::int_elem(&d, i(1)))?;
                self.dense_writable(p)?;
                checked(elem::set_int(d.kind, self.dense_data_mut(p), k, i(2)))?;
                Ok(Val::I(0))
            })(),
            "cirka_dense_byte" => (|| {
                let (p, d) = self.dense_of(a[0])?;
                let k = checked(check::byte(&d, i(1)))?;
                Ok(Val::I(i64::from(self.dense_data(p)[k])))
            })(),
            "cirka_dense_from_bytes" => (|| {
                let src = self.dense_bytes_arg(a[1])?;
                let (kind, _) = checked(check::from_bytes(i(0), src.len()))?;
                Ok(self.new_dense(kind, src))
            })(),
            "cirka_dense_from_words" => (|| {
                let src = self.dense_bytes_arg(a[1])?;
                let float = i(2) != 0;
                let (kind, _, bytes) = checked(check::from_words(i(0), src.len(), float))?;
                let mut data = zeroed(bytes)?;
                for (k, w) in src.as_chunks::<8>().0.iter().enumerate() {
                    if float {
                        checked(elem::set_float(kind, &mut data, k, f64::from_ne_bytes(*w)))?;
                    } else {
                        checked(elem::set_int(kind, &mut data, k, i64::from_ne_bytes(*w)))?;
                    }
                }
                Ok(self.new_dense(kind, data))
            })(),
            "cirka_dense_to_words" => (|| {
                let (p, d) = self.dense_of(a[0])?;
                let float = i(1) != 0;
                let len = checked(check::to_words(&d, float))?;
                let mut out = zeroed(len)?;
                let src = self.dense_data(p);
                for (k, w) in out.as_chunks_mut::<8>().0.iter_mut().enumerate() {
                    *w = if float {
                        checked(elem::get_float(d.kind, src, k))?.to_ne_bytes()
                    } else {
                        checked(elem::get_int(d.kind, src, k))?.to_ne_bytes()
                    };
                }
                Ok(self.new_bytes(out))
            })(),
            "cirka_dense_convert" => (|| {
                let (px, x) = self.dense_of(a[0])?;
                let (py, y) = self.dense_of(a[2])?;
                let (xr, yr, n) = checked(check::convert(&x, i(1), &y, i(3), i(4)))?;
                self.dense_writable(py)?;
                Self::dense_disjoint(py, yr, &[(px, xr)])?;
                let src = self.dense_input(px, xr);
                let out = yr.of_mut(self.dense_data_mut(py));
                checked(elem::convert(x.kind, &src, y.kind, out, n))?;
                Ok(Val::I(0))
            })(),
            "cirka_dense_map" => (|| {
                let (px, x) = self.dense_of(a[2])?;
                let (py, y) = self.dense_of(a[4])?;
                let op = i(0);
                let (xr, yr, n) = checked(check::map(op, &x, i(3), &y, i(5), i(6)))?;
                self.dense_writable(py)?;
                Self::dense_disjoint(py, yr, &[(px, xr)])?;
                let src = self.dense_input(px, xr);
                let out = yr.of_mut(self.dense_data_mut(py));
                let alpha = f(1) as f32;
                checked(match op {
                    MAP_AXPY => kernels::axpy(alpha, &src, out, n),
                    MAP_SCALE => kernels::scale(alpha, &src, out, n),
                    MAP_ADD => kernels::add(&src, out, n),
                    MAP_MUL => kernels::mul(&src, out, n),
                    _ => kernels::softmax(&src, out, n),
                })?;
                Ok(Val::I(0))
            })(),
            "cirka_dense_rmsnorm" => (|| {
                let (px, x) = self.dense_of(a[0])?;
                let (pw, w) = self.dense_of(a[2])?;
                let (py, y) = self.dense_of(a[4])?;
                let ([xr, wr, yr], n) =
                    checked(check::rmsnorm(&x, i(1), &w, i(3), &y, i(5), i(6)))?;
                self.dense_writable(py)?;
                Self::dense_disjoint(py, yr, &[(px, xr), (pw, wr)])?;
                let (xs, ws) = (self.dense_input(px, xr), self.dense_input(pw, wr));
                let out = yr.of_mut(self.dense_data_mut(py));
                checked(kernels::rmsnorm(&xs, &ws, f(7) as f32, out, n, f32::sqrt))?;
                Ok(Val::I(0))
            })(),
            "cirka_dense_rope_cache" => (|| {
                let (pc, c) = self.dense_of(a[0])?;
                let (cr, d) = checked(check::rope_cache(&c, i(1), i(3)))?;
                self.dense_writable(pc)?;
                let libm = kernels::LibmF32 {
                    powf: f32::powf,
                    cosf: f32::cos,
                    sinf: f32::sin,
                };
                let out = cr.of_mut(self.dense_data_mut(pc));
                checked(kernels::rope_cache(i(2) as f32, d, f(4) as f32, out, &libm))?;
                Ok(Val::I(0))
            })(),
            "cirka_dense_rope" => (|| {
                let (pc, c) = self.dense_of(a[0])?;
                let (py, y) = self.dense_of(a[2])?;
                let (cr, yr, n) = checked(check::rope(&c, i(1), &y, i(3), i(4)))?;
                self.dense_writable(py)?;
                Self::dense_disjoint(py, yr, &[(pc, cr)])?;
                let cs = self.dense_input(pc, cr);
                let out = yr.of_mut(self.dense_data_mut(py));
                checked(kernels::rope(&cs, out, n))?;
                Ok(Val::I(0))
            })(),
            "cirka_dense_dot" => (|| {
                let (px, x) = self.dense_of(a[0])?;
                let (py, y) = self.dense_of(a[2])?;
                let (xr, yr, n) = checked(check::dot(&x, i(1), &y, i(3), i(4)))?;
                let (xs, ys) = (xr.of(self.dense_data(px)), yr.of(self.dense_data(py)));
                checked(kernels::dot(x.kind, xs, y.kind, ys, n)).map(|s| Val::F(f64::from(s)))
            })(),
            "cirka_dense_gemv" => (|| {
                let (pa, ad) = self.dense_of(a[4])?;
                let (px, xd) = self.dense_of(a[7])?;
                let (py, yd) = self.dense_of(a[10])?;
                let trans = i(0) != 0;
                let g = checked(check::gemv(
                    trans,
                    i(1),
                    i(2),
                    &ad,
                    i(5),
                    i(6),
                    &xd,
                    i(8),
                    &yd,
                    i(11),
                ))?;
                self.dense_writable(py)?;
                Self::dense_disjoint(py, g.y, &[(pa, g.a), (px, g.x)])?;
                let (am, xs) = (self.dense_input(pa, g.a), self.dense_input(px, g.x));
                let out = g.y.of_mut(self.dense_data_mut(py));
                checked(kernels::gemv(
                    trans,
                    g.rows,
                    g.cols,
                    f(3) as f32,
                    ad.kind,
                    &am,
                    g.lda,
                    &xs,
                    f(9) as f32,
                    out,
                ))?;
                Ok(Val::I(0))
            })(),
            "cirka_dense_gemm" => (|| {
                let (pa, ad) = self.dense_of(a[6])?;
                let (pb, bd) = self.dense_of(a[9])?;
                let (pc, cd) = self.dense_of(a[13])?;
                let (ta, tb) = (i(0) != 0, i(1) != 0);
                let g = checked(check::gemm(
                    ta,
                    tb,
                    i(2),
                    i(3),
                    i(4),
                    &ad,
                    i(7),
                    i(8),
                    &bd,
                    i(10),
                    i(11),
                    &cd,
                    i(14),
                    i(15),
                ))?;
                self.dense_writable(pc)?;
                Self::dense_disjoint(pc, g.c, &[(pa, g.a), (pb, g.b)])?;
                let (am, bm) = (self.dense_input(pa, g.a), self.dense_input(pb, g.b));
                let out = g.c.of_mut(self.dense_data_mut(pc));
                checked(kernels::gemm(
                    ta,
                    tb,
                    g.m,
                    g.n,
                    g.k,
                    f(5) as f32,
                    &am,
                    g.lda,
                    &bm,
                    g.ldb,
                    f(12) as f32,
                    out,
                    g.ldc,
                ))?;
                Ok(Val::I(0))
            })(),
            "cirka_dense_addr" => (|| {
                let (p, _) = self.dense_of(a[0])?;
                Ok(Val::I(self.dense_data_mut(p).as_mut_ptr() as i64))
            })(),
            "cirka_dense_touch" => (|| {
                if let Val::P(p) = a[0] {
                    self.obj(p)?;
                }
                Ok(Val::I(0))
            })(),
            "cirka_dense_store" => (|| {
                let (p, d) = self.dense_of(a[0])?;
                let r = checked(check::c_range(&d, i(1), i(2)))?;
                checked(check::c_memory(r, i(3)))?;
                let b = self.dense_input(p, r);
                crate::ffi::bytes_store(i(3), &b).or_else(fault)?;
                Ok(Val::I(0))
            })(),
            "cirka_dense_load" => (|| {
                let (p, d) = self.dense_of(a[0])?;
                let r = checked(check::c_range(&d, i(1), i(2)))?;
                self.dense_writable(p)?;
                checked(check::c_memory(r, i(3)))?;
                let b = crate::ffi::bytes_load(i(3), r.len).or_else(fault)?;
                r.of_mut(self.dense_data_mut(p)).copy_from_slice(&b);
                Ok(Val::I(0))
            })(),
            // The interpreter always computes with the scalar kernels.
            "cirka_dense_kernels" => Ok(Val::I(0)),
            _ => return None,
        })
    }

    /// `cirka_dense_unique(o)`: `o` itself (the reference handed over) when
    /// its count is 1, else a copy, counted in `array_copies`, and the
    /// reference to `o` dropped (19-dense-simd.md §5.4, §8.1). On an error
    /// the reference is dropped too, as natively.
    fn dense_unique(&mut self, v: Val) -> R<Val> {
        let (p, d) = match self.dense_of(v) {
            Ok(x) => x,
            Err(e) => {
                self.drop_val(v)?;
                return Err(e);
            }
        };
        if self.heap[p as usize].rc == 1 {
            return Ok(v);
        }
        let data = self.dense_data(p).to_vec();
        let c = self.new_dense(d.kind, data);
        self.stats.array_copies += 1;
        self.drop_val(v)?;
        Ok(c)
    }
}
