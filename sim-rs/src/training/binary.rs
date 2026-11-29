//! Compact binary episodes for distributed PPO (`pac-worker --rl-ppo-save/--rl-ppo-load`).
//!
//! A shard's episodes as JSON run to gigabytes and take minutes to format; here every number is
//! its raw little-endian bytes, so a saved shard reads back bit for bit. The destructuring below
//! names every field, so adding one to `Episode`, `Decision` or `ActionOption` fails to compile
//! until it is stored too.
use super::*;
use std::io::{Read, Write};

const MAGIC: &[u8; 8] = b"PACEPS01";
type R<T> = std::io::Result<T>;

struct Out<W: Write>(W);
impl<W: Write> Out<W> {
    fn bytes(&mut self, b: &[u8]) -> R<()> {
        self.0.write_all(b)
    }
    fn u64(&mut self, v: u64) -> R<()> {
        self.bytes(&v.to_le_bytes())
    }
    fn f64(&mut self, v: f64) -> R<()> {
        self.bytes(&v.to_le_bytes())
    }
    fn flag(&mut self, on: bool) -> R<()> {
        self.bytes(&[on as u8])
    }
    fn floats(&mut self, v: &[f64]) -> R<()> {
        self.u64(v.len() as u64)?;
        let mut buf = Vec::with_capacity(v.len() * 8);
        for x in v {
            buf.extend_from_slice(&x.to_le_bytes());
        }
        self.bytes(&buf)
    }
    fn text(&mut self, s: &str) -> R<()> {
        self.u64(s.len() as u64)?;
        self.bytes(s.as_bytes())
    }
    fn opt<T>(&mut self, v: &Option<T>, f: impl FnOnce(&mut Self, &T) -> R<()>) -> R<()> {
        self.flag(v.is_some())?;
        match v {
            Some(x) => f(self, x),
            None => Ok(()),
        }
    }
    fn of64(&mut self, v: &Option<f64>) -> R<()> {
        self.opt(v, |o, x| o.f64(*x))
    }
    fn ou64(&mut self, v: Option<u64>) -> R<()> {
        self.opt(&v, |o, x| o.u64(*x))
    }
    fn option(&mut self, a: &ActionOption) -> R<()> {
        let ActionOption {
            kind,
            bias,
            kind_bias,
            details,
            tokens,
            entities,
            move_intent,
            late_board_effects,
            move_visit,
            stage20_town_economy,
            early_market,
            imitation_kind,
            imitation_target,
        } = a;
        self.text(kind)?;
        self.of64(bias)?;
        self.of64(kind_bias)?;
        self.floats(details)?;
        self.u64(tokens.len() as u64)?;
        for t in tokens {
            self.u64(*t as u64)?;
        }
        self.floats(entities)?;
        self.ou64(move_intent.map(|x| x as u64))?;
        for v in [
            late_board_effects,
            move_visit,
            stage20_town_economy,
            early_market,
        ] {
            self.opt(v, |o, x| o.floats(x))?;
        }
        self.of64(imitation_kind)?;
        self.of64(imitation_target)
    }
    fn decision(&mut self, d: &Decision) -> R<()> {
        let Decision {
            state,
            options,
            chosen,
            actor_weight,
            actor_target,
            target_weight,
            strategy,
            draft,
            steering,
            log_probability,
            value,
            stage,
            target_temperature,
            greedy_target_mix,
            critic_input,
            preparation_state,
            search_target,
            craft_target,
            search_values,
            search_horizon,
            rollout_menu: _,
        } = d;
        self.floats(state)?;
        self.u64(options.len() as u64)?;
        for o in options {
            self.option(o)?;
        }
        self.u64(*chosen as u64)?;
        self.of64(actor_weight)?;
        self.opt(actor_target, |o, x| o.floats(x))?;
        self.of64(target_weight)?;
        self.ou64(strategy.map(|x| x as i64 as u64))?;
        self.opt(draft, |o, x| o.text(x))?;
        self.opt(steering, |o, x| o.floats(x))?;
        self.of64(log_probability)?;
        self.of64(value)?;
        self.ou64(stage.map(u64::from))?;
        self.of64(target_temperature)?;
        self.of64(greedy_target_mix)?;
        self.opt(critic_input, |o, x| o.floats(x))?;
        self.ou64(*preparation_state)?;
        self.opt(search_target, |o, x| o.floats(x))?;
        self.ou64(craft_target.map(|x| x as u64))?;
        self.opt(search_values, |o, values| {
            o.u64(values.len() as u64)?;
            for SearchValue { index, mean, sd, n } in values {
                o.u64(*index as u64)?;
                o.f64(*mean)?;
                o.f64(*sd)?;
                o.u64(*n as u64)?;
            }
            Ok(())
        })?;
        self.ou64(search_horizon.map(u64::from))
    }
    fn episode(&mut self, e: &Episode) -> R<()> {
        let Episode {
            place,
            frozen_opponent_score,
            craft_opponent_score,
            decisions,
            actor_start_stage,
            rounds,
            round_outcomes,
        } = e;
        self.f64(*place)?;
        self.of64(frozen_opponent_score)?;
        self.of64(craft_opponent_score)?;
        self.u64(decisions.len() as u64)?;
        for d in decisions {
            self.decision(d)?;
        }
        self.ou64(actor_start_stage.map(u64::from))?;
        self.u64(rounds.len() as u64)?;
        for (s, v) in rounds {
            self.u64(u64::from(*s))?;
            self.f64(*v)?;
        }
        self.u64(round_outcomes.len() as u64)?;
        for RoundOutcome {
            stage,
            result,
            hp_lost,
            life,
            gold,
            level,
            opponent,
        } in round_outcomes
        {
            self.u64(u64::from(*stage))?;
            for x in [result, hp_lost, life, gold, level] {
                self.f64(*x)?;
            }
            self.text(opponent)?;
        }
        Ok(())
    }
}

pub fn write_episodes(w: impl Write, episodes: &[Episode]) -> Result<(), String> {
    let mut o = Out(w);
    (|| {
        o.bytes(MAGIC)?;
        o.u64(episodes.len() as u64)?;
        for e in episodes {
            o.episode(e)?;
        }
        o.0.flush()
    })()
    .map_err(|e| e.to_string())
}

struct In<T: Read>(T);
impl<T: Read> In<T> {
    fn array<const N: usize>(&mut self) -> R<[u8; N]> {
        let mut b = [0; N];
        self.0.read_exact(&mut b)?;
        Ok(b)
    }
    fn u64(&mut self) -> R<u64> {
        Ok(u64::from_le_bytes(self.array()?))
    }
    fn len(&mut self) -> R<usize> {
        let n = self.u64()?;
        if n > 1 << 34 {
            return Err(std::io::Error::other("corrupt episode file"));
        }
        Ok(n as usize)
    }
    fn usize(&mut self) -> R<usize> {
        Ok(self.u64()? as usize)
    }
    fn u32(&mut self) -> R<u32> {
        u32::try_from(self.u64()?).map_err(|_| std::io::Error::other("corrupt episode file"))
    }
    fn f64(&mut self) -> R<f64> {
        Ok(f64::from_le_bytes(self.array()?))
    }
    fn flag(&mut self) -> R<bool> {
        Ok(self.array::<1>()?[0] != 0)
    }
    fn floats(&mut self) -> R<Vec<f64>> {
        let n = self.len()?;
        let mut buf = vec![0u8; n * 8];
        self.0.read_exact(&mut buf)?;
        Ok(buf
            .chunks_exact(8)
            .map(|c| f64::from_le_bytes(c.try_into().unwrap()))
            .collect())
    }
    fn text(&mut self) -> R<String> {
        let n = self.len()?;
        let mut buf = vec![0u8; n];
        self.0.read_exact(&mut buf)?;
        String::from_utf8(buf).map_err(|_| std::io::Error::other("corrupt episode text"))
    }
    fn opt<V>(&mut self, f: impl FnOnce(&mut Self) -> R<V>) -> R<Option<V>> {
        if self.flag()? {
            f(self).map(Some)
        } else {
            Ok(None)
        }
    }
    fn of64(&mut self) -> R<Option<f64>> {
        self.opt(Self::f64)
    }
    fn option(&mut self) -> R<ActionOption> {
        Ok(ActionOption {
            kind: self.text()?,
            bias: self.of64()?,
            kind_bias: self.of64()?,
            details: self.floats()?,
            tokens: {
                let n = self.len()?;
                (0..n).map(|_| self.usize()).collect::<R<_>>()?
            },
            entities: self.floats()?,
            move_intent: self.opt(Self::usize)?,
            late_board_effects: self.opt(Self::floats)?,
            move_visit: self.opt(Self::floats)?,
            stage20_town_economy: self.opt(Self::floats)?,
            early_market: self.opt(Self::floats)?,
            imitation_kind: self.of64()?,
            imitation_target: self.of64()?,
        })
    }
    fn decision(&mut self) -> R<Decision> {
        Ok(Decision {
            state: self.floats()?,
            options: {
                let n = self.len()?;
                (0..n).map(|_| self.option()).collect::<R<_>>()?
            },
            chosen: self.usize()?,
            actor_weight: self.of64()?,
            actor_target: self.opt(Self::floats)?,
            target_weight: self.of64()?,
            strategy: self.opt(|i| Ok(i.u64()? as i64 as i32))?,
            draft: self.opt(Self::text)?,
            steering: self.opt(|i| {
                let v = i.floats()?;
                <[f64; 2]>::try_from(v).map_err(|_| std::io::Error::other("corrupt steering"))
            })?,
            log_probability: self.of64()?,
            value: self.of64()?,
            stage: self.opt(Self::u32)?,
            target_temperature: self.of64()?,
            greedy_target_mix: self.of64()?,
            critic_input: self.opt(|i| Ok(i.floats()?.into()))?,
            preparation_state: self.opt(Self::u64)?,
            search_target: self.opt(Self::floats)?,
            craft_target: self.opt(Self::usize)?,
            search_values: self.opt(|i| {
                let n = i.len()?;
                (0..n)
                    .map(|_| {
                        Ok(SearchValue {
                            index: i.usize()?,
                            mean: i.f64()?,
                            sd: i.f64()?,
                            n: i.usize()?,
                        })
                    })
                    .collect()
            })?,
            search_horizon: self.opt(Self::u32)?,
            rollout_menu: None,
        })
    }
    fn episode(&mut self) -> R<Episode> {
        Ok(Episode {
            place: self.f64()?,
            frozen_opponent_score: self.of64()?,
            craft_opponent_score: self.of64()?,
            decisions: {
                let n = self.len()?;
                (0..n).map(|_| self.decision()).collect::<R<_>>()?
            },
            actor_start_stage: self.opt(Self::u32)?,
            rounds: {
                let n = self.len()?;
                (0..n)
                    .map(|_| Ok((self.u32()?, self.f64()?)))
                    .collect::<R<_>>()?
            },
            round_outcomes: {
                let n = self.len()?;
                (0..n)
                    .map(|_| {
                        Ok(RoundOutcome {
                            stage: self.u32()?,
                            result: self.f64()?,
                            hp_lost: self.f64()?,
                            life: self.f64()?,
                            gold: self.f64()?,
                            level: self.f64()?,
                            opponent: self.text()?,
                        })
                    })
                    .collect::<R<_>>()?
            },
        })
    }
}

pub fn read_episodes(r: impl Read) -> Result<Vec<Episode>, String> {
    let mut i = In(r);
    (|| {
        if &i.array::<8>()? != MAGIC {
            return Err(std::io::Error::other("not a PPO episode file"));
        }
        let n = i.len()?;
        (0..n).map(|_| i.episode()).collect()
    })()
    .map_err(|e| e.to_string())
}
