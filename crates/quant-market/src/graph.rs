//! Explicit acyclic dependency graph (`MarketGraph`) for derived curve/surface bootstrapping.
//!
//! Replaces QuantLib's hidden `Observer`/`Observable` invalidation graph with an explicit,
//! cycle-checked DAG. When a subset of raw market quotes is bumped, `build_bumped` re-runs
//! ONLY the builders whose declared dependencies are affected, preserving `Arc::ptr_eq` on
//! every unaffected curve and volatility surface.

use chrono::NaiveDate;
use quant_curves::Curve;
use quant_surfaces::VolSurface;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use crate::bump::Shift;
use crate::context::MarketContext;
use crate::error::MarketError;
use crate::keys::{CurveId, FxPair, QuoteKey, SpotId, VolSurfaceId};

/// Map of raw market quotes passed into curve and surface builders.
pub type QuoteMap = BTreeMap<QuoteKey, f64>;

/// Curve builder closure: receives raw quotes and the partially built `MarketContext`
/// (which already contains all declared upstream `curve_deps`).
pub type CurveBuilderFn =
    Arc<dyn Fn(&QuoteMap, &MarketContext) -> Result<Arc<dyn Curve>, MarketError> + Send + Sync>;

/// Vol surface builder closure: receives raw quotes and the `MarketContext` containing all curves.
pub type SurfaceBuilderFn = Arc<
    dyn Fn(&QuoteMap, &MarketContext) -> Result<Arc<dyn VolSurface>, MarketError> + Send + Sync,
>;

struct CurveNode {
    quote_deps: Vec<QuoteKey>,
    curve_deps: Vec<CurveId>,
    builder: CurveBuilderFn,
}

struct SurfaceNode {
    quote_deps: Vec<QuoteKey>,
    curve_deps: Vec<CurveId>,
    builder: SurfaceBuilderFn,
}

/// Explicit acyclic builder graph from raw quotes -> derived curves -> derived vol surfaces.
#[derive(Default)]
pub struct MarketGraph {
    quotes: QuoteMap,
    spots: BTreeMap<SpotId, f64>,
    fx_rates: BTreeMap<FxPair, f64>,
    curve_nodes: BTreeMap<CurveId, CurveNode>,
    surface_nodes: BTreeMap<VolSurfaceId, SurfaceNode>,
}

impl MarketGraph {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_quote(mut self, key: impl Into<QuoteKey>, value: f64) -> Self {
        self.quotes.insert(key.into(), value);
        self
    }

    pub fn with_spot(mut self, id: impl Into<SpotId>, value: f64) -> Self {
        self.spots.insert(id.into(), value);
        self
    }

    pub fn with_fx(mut self, pair: FxPair, rate: f64) -> Self {
        self.fx_rates.insert(pair, rate);
        self
    }

    /// Register a derived curve node with its explicit quote and upstream curve dependencies.
    pub fn add_curve_node<F>(
        mut self,
        id: impl Into<CurveId>,
        quote_deps: Vec<QuoteKey>,
        curve_deps: Vec<CurveId>,
        builder: F,
    ) -> Self
    where
        F: Fn(&QuoteMap, &MarketContext) -> Result<Arc<dyn Curve>, MarketError>
            + Send
            + Sync
            + 'static,
    {
        self.curve_nodes.insert(
            id.into(),
            CurveNode {
                quote_deps,
                curve_deps,
                builder: Arc::new(builder),
            },
        );
        self
    }

    /// Register a derived vol surface node with its explicit quote and curve dependencies.
    pub fn add_surface_node<F>(
        mut self,
        id: impl Into<VolSurfaceId>,
        quote_deps: Vec<QuoteKey>,
        curve_deps: Vec<CurveId>,
        builder: F,
    ) -> Self
    where
        F: Fn(&QuoteMap, &MarketContext) -> Result<Arc<dyn VolSurface>, MarketError>
            + Send
            + Sync
            + 'static,
    {
        self.surface_nodes.insert(
            id.into(),
            SurfaceNode {
                quote_deps,
                curve_deps,
                builder: Arc::new(builder),
            },
        );
        self
    }

    /// Kahn's topological sort of `curve_nodes`. Returns `Err(MarketError::CyclicDependency)` on cycles.
    fn topo_sort_curves(&self) -> Result<Vec<CurveId>, MarketError> {
        let mut in_degree: BTreeMap<CurveId, usize> = BTreeMap::new();
        let mut dependents: BTreeMap<CurveId, Vec<CurveId>> = BTreeMap::new();

        for (id, node) in &self.curve_nodes {
            in_degree.entry(id.clone()).or_insert(0);
            for dep in &node.curve_deps {
                if self.curve_nodes.contains_key(dep) {
                    *in_degree.entry(id.clone()).or_insert(0) += 1;
                    dependents
                        .entry(dep.clone())
                        .or_default()
                        .push(id.clone());
                }
            }
        }

        let mut queue: VecDeque<CurveId> = in_degree
            .iter()
            .filter_map(|(k, &deg)| if deg == 0 { Some(k.clone()) } else { None })
            .collect();

        let mut order = Vec::with_capacity(self.curve_nodes.len());
        while let Some(curr) = queue.pop_front() {
            order.push(curr.clone());
            if let Some(children) = dependents.get(&curr) {
                for child in children {
                    let deg = in_degree.get_mut(child).unwrap();
                    *deg -= 1;
                    if *deg == 0 {
                        queue.push_back(child.clone());
                    }
                }
            }
        }

        if order.len() != self.curve_nodes.len() {
            let stuck: Vec<String> = in_degree
                .into_iter()
                .filter(|(_, d)| *d > 0)
                .map(|(k, _)| k.0)
                .collect();
            return Err(MarketError::CyclicDependency(stuck.join(", ")));
        }

        Ok(order)
    }

    /// Build the full base [`MarketContext`] from all registered quotes and nodes.
    pub fn build_base(&self, valuation_date: NaiveDate) -> Result<MarketContext, MarketError> {
        let order = self.topo_sort_curves()?;
        let mut ctx = MarketContext::new(valuation_date);
        for (id, &val) in &self.spots {
            ctx = ctx.with_spot(id.clone(), val);
        }
        for (pair, &rate) in &self.fx_rates {
            ctx = ctx.with_fx(pair.clone(), rate);
        }
        for id in order {
            let node = &self.curve_nodes[&id];
            let curve = (node.builder)(&self.quotes, &ctx).map_err(|e| {
                MarketError::BuildFailed {
                    node: id.0.clone(),
                    reason: e.to_string(),
                }
            })?;
            ctx = ctx.with_curve(id, curve);
        }
        for (id, node) in &self.surface_nodes {
            let surface = (node.builder)(&self.quotes, &ctx).map_err(|e| {
                MarketError::BuildFailed {
                    node: id.0.clone(),
                    reason: e.to_string(),
                }
            })?;
            ctx = ctx.with_vol_surface(id.clone(), surface);
        }
        Ok(ctx)
    }

    /// Build a bumped [`MarketContext`] from `base` by applying `quote_bumps`.
    ///
    /// Re-runs ONLY curve/surface nodes transitively dependent on the bumped quotes;
    /// all unaffected curves and surfaces remain shared (`Arc::ptr_eq`) with `base`.
    pub fn build_bumped(
        &self,
        base: &MarketContext,
        quote_bumps: &[(QuoteKey, Shift)],
    ) -> Result<MarketContext, MarketError> {
        let order = self.topo_sort_curves()?;

        let mut bumped_quotes = self.quotes.clone();
        let mut dirty_quotes = BTreeSet::new();
        for (q, shift) in quote_bumps {
            let base_val = self
                .quotes
                .get(q)
                .copied()
                .ok_or_else(|| MarketError::MissingQuote(q.0.clone()))?;
            bumped_quotes.insert(q.clone(), shift.apply(base_val));
            dirty_quotes.insert(q.clone());
        }

        // Propagate dirtiness through curve nodes in topological order.
        let mut dirty_curves = BTreeSet::new();
        for id in &order {
            let node = &self.curve_nodes[id];
            let touched_quote = node.quote_deps.iter().any(|q| dirty_quotes.contains(q));
            let touched_curve = node.curve_deps.iter().any(|c| dirty_curves.contains(c));
            if touched_quote || touched_curve {
                dirty_curves.insert(id.clone());
            }
        }

        // Start from `base.clone()` so unaffected Arcs stay pointer-equal.
        let mut ctx = base.clone();
        for id in order {
            if dirty_curves.contains(&id) {
                let node = &self.curve_nodes[&id];
                let curve = (node.builder)(&bumped_quotes, &ctx).map_err(|e| {
                    MarketError::BuildFailed {
                        node: id.0.clone(),
                        reason: e.to_string(),
                    }
                })?;
                ctx = ctx.with_curve(id, curve);
            }
        }

        for (id, node) in &self.surface_nodes {
            let touched_quote = node.quote_deps.iter().any(|q| dirty_quotes.contains(q));
            let touched_curve = node.curve_deps.iter().any(|c| dirty_curves.contains(c));
            if touched_quote || touched_curve {
                let surface = (node.builder)(&bumped_quotes, &ctx).map_err(|e| {
                    MarketError::BuildFailed {
                        node: id.0.clone(),
                        reason: e.to_string(),
                    }
                })?;
                ctx = ctx.with_vol_surface(id.clone(), surface);
            }
        }

        Ok(ctx)
    }
}
