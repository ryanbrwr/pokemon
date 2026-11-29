import * as E from "../../../.upstream/app/core/effects/effect"
import { ItemEffects } from "../../../.upstream/app/core/effects/items"
import { PassiveEffects } from "../../../.upstream/app/core/effects/passives"
import { DishEffects } from "../../../.upstream/app/core/effects/dishes"
import * as S from "../../../.upstream/app/core/effects/synergies"
import * as P from "../../../.upstream/app/core/effects/passives"
import * as I from "../../../.upstream/app/core/effects/items"
const bases = ["OnSpawnEffect","OnDishConsumedEffect","OnItemGainedEffect","OnItemRemovedEffect","OnStageStartEffect","OnChangePositionEffect","OnEvolutionEffect","OnSpotlightChangeEffect","OnBenchedDuringFightEffect","OnSimulationStartEffect","OnItemDroppedEffect","OnKillEffect","OnDeathEffect","OnResurrectingEffect","OnResurrectionEffect","PeriodicEffect","OnHitEffect","OnAttackEffect","OnAbilityCastEffect","OnDamageReceivedEffect","OnAttackReceivedEffect","OnDamageDealtEffect","OnMoveEffect","OnShieldDepletedEffect","OnGroundDiggingEffect"]
function chain(o: any) { const out: string[] = []; let p = Object.getPrototypeOf(o); while (p && p.constructor !== Object) { out.push(p.constructor.name); p = Object.getPrototypeOf(p) } return out }
function base(o: any) { return chain(o).find(n => bases.includes(n)) ?? chain(o).join(">") }
function desc(e: any) { const isFn = typeof e === "function" && !(e.prototype instanceof E.Effect); const inst = isFn ? e() : e; return { fn: isFn, cls: inst.constructor.name, base: base(inst), chain: chain(inst), priority: inst.priority, origin: inst.origin } }
const dump = (t: any) => Object.fromEntries(Object.entries(t).map(([k, v]: any) => [k, (v ?? []).map(desc)]))
const classes = (m: any) => Object.fromEntries(Object.entries(m).filter(([k, v]: any) => typeof v === "function" && v.prototype instanceof E.Effect).map(([k, v]: any) => [k, chain(Object.create(v.prototype))]))
const insts = (m: any) => Object.fromEntries(Object.entries(m).filter(([k, v]: any) => v instanceof E.Effect).map(([k, v]: any) => [k, desc(v)]))
const fns = (m: any) => Object.entries(m).filter(([k, v]: any) => typeof v === "function" && !(v.prototype instanceof E.Effect)).map(([k]) => k)
console.log(JSON.stringify({ items: dump(ItemEffects), passives: dump(PassiveEffects), dishes: dump(DishEffects),
  synergyClasses: classes(S), synergyInstances: insts(S), synergyFns: fns(S), passiveClasses: classes(P), passiveInstances: insts(P), passiveFns: fns(P), itemClasses: classes(I), itemInstances: insts(I), itemFns: fns(I) }))
