use super::board_data::{Data, Row};
use candle_core::{D, DType, Device, Module, Result, Tensor};
use candle_nn::{Embedding, LayerNorm, Linear, VarBuilder, embedding, layer_norm, linear};
struct Block {
    input: Linear,
    output: Linear,
    n1: LayerNorm,
    n2: LayerNorm,
    l1: Linear,
    l2: Linear,
}
impl Block {
    fn new(w: usize, v: VarBuilder) -> Result<Self> {
        Ok(Self {
            input: linear(w, w * 3, v.pp("self_attn.in_proj"))?,
            output: linear(w, w, v.pp("self_attn.out_proj"))?,
            n1: layer_norm(w, 1e-5, v.pp("norm1"))?,
            n2: layer_norm(w, 1e-5, v.pp("norm2"))?,
            l1: linear(w, w * 2, v.pp("linear1"))?,
            l2: linear(w * 2, w, v.pp("linear2"))?,
        })
    }
    fn apply(&self, x: Tensor, mask: &Tensor) -> Result<Tensor> {
        let (b, n, w) = x.dims3()?;
        let d = w / 4;
        let projected = self.input.forward(&self.n1.forward(&x)?)?;
        let head = |offset| {
            projected
                .narrow(2, offset, w)?
                .reshape((b, n, 4, d))?
                .transpose(1, 2)?
                .contiguous()?
                .reshape((4 * b, n, d))
        };
        let q = head(0)?;
        let k = head(w)?;
        let v = head(2 * w)?;
        let logits = (q.matmul(&k.transpose(1, 2)?.contiguous()?)? / (d as f64).sqrt())?
            .reshape((b, 4, n, n))?;
        let mask = mask
            .unsqueeze(1)?
            .unsqueeze(1)?
            .broadcast_as(logits.shape())?;
        let masked = mask.where_cond(
            &logits,
            &Tensor::full(f32::NEG_INFINITY, logits.shape(), logits.device())?,
        )?;
        let weights = candle_nn::ops::softmax(&masked, D::Minus1)?.reshape((4 * b, n, n))?;
        let output = weights
            .matmul(&v)?
            .reshape((b, 4, n, d))?
            .transpose(1, 2)?
            .contiguous()?
            .reshape((b, n, w))?;
        let x = (x + self.output.forward(&output)?)?;
        let ff = self
            .l2
            .forward(&self.l1.forward(&self.n2.forward(&x)?)?.relu()?)?;
        x + ff
    }
}
pub struct Net {
    names: Embedding,
    stars: Embedding,
    places: Embedding,
    items: Embedding,
    stage: Embedding,
    traits: Linear,
    static_proj: Linear,
    table: Tensor,
    layers: Vec<Linear>,
    blocks: Vec<Block>,
    head: [Linear; 2],
}
impl Net {
    pub fn new(
        data: &Data,
        width: usize,
        layers: usize,
        attention: bool,
        vb: VarBuilder,
    ) -> Result<Self> {
        let n = data.table.len();
        let sw = data.table[0].len();
        let table = Tensor::from_vec(
            data.table.iter().flatten().copied().collect::<Vec<_>>(),
            (n, sw),
            &Device::Cpu,
        )?;
        let mut body = vec![];
        let mut blocks = vec![];
        for i in 0..layers {
            if attention {
                blocks.push(Block::new(width, vb.pp(format!("body.layers.{i}")))?)
            } else {
                body.push(linear(width, width, vb.pp(format!("body.{}", 2 * i)))?)
            }
        }
        Ok(Self {
            names: embedding(data.names.len() + 1, width, vb.pp("name"))?,
            stars: embedding(5, width, vb.pp("star"))?,
            places: embedding(33, width, vb.pp("place"))?,
            items: embedding(data.items.len() + 1, width, vb.pp("item"))?,
            stage: embedding(40, width, vb.pp("stage"))?,
            traits: linear(data.types.len(), width, vb.pp("traits"))?,
            static_proj: linear(sw, width, vb.pp("static"))?,
            table,
            layers: body,
            blocks,
            head: [
                linear(2 * width, 2 * width, vb.pp("head.0"))?,
                linear(2 * width, 1, vb.pp("head.2"))?,
            ],
        })
    }
    pub fn score(&self, rows: &[&Row]) -> Result<Tensor> {
        let b = rows.len();
        let device = &Device::Cpu;
        let names = Tensor::from_vec(
            rows.iter().flat_map(|r| r.name).collect::<Vec<_>>(),
            (b, 12),
            device,
        )?;
        let star = Tensor::from_vec(
            rows.iter().flat_map(|r| r.star).collect::<Vec<_>>(),
            (b, 12),
            device,
        )?;
        let place = Tensor::from_vec(
            rows.iter().flat_map(|r| r.place).collect::<Vec<_>>(),
            (b, 12),
            device,
        )?;
        let held = Tensor::from_vec(
            rows.iter().flat_map(|r| r.held).collect::<Vec<_>>(),
            (b, 12, 4),
            device,
        )?;
        let stage = Tensor::from_vec(rows.iter().map(|r| r.stage).collect::<Vec<_>>(), b, device)?;
        let traits = Tensor::from_vec(
            rows.iter()
                .flat_map(|r| r.traits.iter().copied())
                .collect::<Vec<_>>(),
            (b, rows[0].traits.len()),
            device,
        )?;
        let static_f = self
            .table
            .index_select(&names.flatten_all()?, 0)?
            .reshape((b, 12, self.table.dim(1)?))?;
        let item = self
            .items
            .forward(&held)?
            .broadcast_mul(&held.ne(0u32)?.to_dtype(DType::F32)?.unsqueeze(3)?)?
            .sum(2)?;
        let mut x = (self.names.forward(&names)? + self.stars.forward(&star)?)?
            .add(&self.places.forward(&place)?)?
            .add(&item)?
            .add(&self.static_proj.forward(&static_f)?)?;
        let mut ctx = (self.stage.forward(&stage)? + self.traits.forward(&traits)?)?;
        let keep = names.ne(0u32)?;
        if self.blocks.is_empty() {
            x = x.broadcast_add(&ctx.unsqueeze(1)?)?;
            for l in &self.layers {
                x = l.forward(&x)?.gelu_erf()?;
            }
        } else {
            x = Tensor::cat(&[ctx.unsqueeze(1)?, x], 1)?;
            let mask = Tensor::cat(&[Tensor::ones((b, 1), DType::U8, device)?, keep.clone()], 1)?;
            for layer in &self.blocks {
                x = layer.apply(x, &mask)?
            }
            ctx = x.narrow(1, 0, 1)?.squeeze(1)?;
            x = x.narrow(1, 1, 12)?;
        }
        let keep = keep.to_dtype(DType::F32)?;
        let pooled = x
            .broadcast_mul(&keep.unsqueeze(2)?)?
            .sum(1)?
            .broadcast_div(&keep.sum_keepdim(1)?.clamp(1f32, f32::MAX)?)?;
        self.head[1]
            .forward(
                &self.head[0]
                    .forward(&Tensor::cat(&[pooled, ctx], 1)?)?
                    .gelu_erf()?,
            )?
            .squeeze(1)
    }
}
