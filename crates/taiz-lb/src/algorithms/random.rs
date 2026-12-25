//! Unbiased uniform Random selection algorithm (`random`) with injectable entropy sources.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use taiz_domain::{BackendCandidate, RuntimeGeneration, UpstreamGroupId};
use taiz_observability::SharedErrorSource;

use crate::algorithms::{AlgorithmFactory, LoadBalancingAlgorithm};
use crate::error::LoadBalancerError;
use crate::model::{
    AlgorithmConfig, AlgorithmId, AlgorithmRequirements, AlgorithmStatefulness, EligibleCandidates,
    RandomConfig, RandomSource, RandomSourceConfig, RequestKeyRequirement, SelectionInput,
};

const SPLITMIX_GAMMA: u64 = 0x9E37_79B9_7F4A_7C15;

/// Production random source seeded once from `/dev/urandom` using Rust `std`, then
/// stepped lock-free in memory with a SplitMix64 mixer (`next_u64` performs zero I/O).
#[derive(Debug)]
pub struct SystemRandomSource {
    state: AtomicU64,
    salt: u64,
}

impl SystemRandomSource {
    /// Initializes a production random source seeded from `/dev/urandom`.
    pub fn try_new() -> Result<Self, LoadBalancerError> {
        Self::try_from_entropy_path(Path::new("/dev/urandom"))
    }

    /// Initializes a random source by reading 16 entropy bytes from `path`.
    pub fn try_from_entropy_path(path: &Path) -> Result<Self, LoadBalancerError> {
        let mut file =
            File::open(path).map_err(|err| LoadBalancerError::RandomSourceUnavailable {
                reason: Arc::from("failed to open OS entropy source"),
                source: Some(SharedErrorSource::new(err)),
            })?;
        let mut seed_bytes = [0_u8; 16];
        file.read_exact(&mut seed_bytes).map_err(|err| {
            LoadBalancerError::RandomSourceUnavailable {
                reason: Arc::from("failed to read 16 entropy bytes from OS entropy source"),
                source: Some(SharedErrorSource::new(err)),
            }
        })?;

        let mut lo = [0_u8; 8];
        let mut hi = [0_u8; 8];
        lo.copy_from_slice(&seed_bytes[..8]);
        hi.copy_from_slice(&seed_bytes[8..]);

        Ok(Self {
            state: AtomicU64::new(u64::from_le_bytes(lo)),
            salt: u64::from_le_bytes(hi),
        })
    }
}

impl RandomSource for SystemRandomSource {
    fn next_u64(&self) -> Result<u64, LoadBalancerError> {
        let seq = self.state.fetch_add(SPLITMIX_GAMMA, Ordering::Relaxed);
        Ok(splitmix64(seq ^ self.salt))
    }
}

/// Deterministic seeded SplitMix64 source suitable for reproducible unit/integration tests.
#[derive(Debug)]
pub struct SeededRandomSource {
    state: AtomicU64,
}

impl SeededRandomSource {
    /// Creates a deterministic source initialized at `seed`.
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self {
            state: AtomicU64::new(seed),
        }
    }
}

impl RandomSource for SeededRandomSource {
    fn next_u64(&self) -> Result<u64, LoadBalancerError> {
        let seq = self.state.fetch_add(SPLITMIX_GAMMA, Ordering::Relaxed);
        Ok(splitmix64(seq))
    }
}

const fn splitmix64(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Uniform unbiased Random balancer backed by a [`RandomSource`].
pub struct RandomBalancer {
    group_id: UpstreamGroupId,
    generation: RuntimeGeneration,
    source: Arc<dyn RandomSource>,
}

impl std::fmt::Debug for RandomBalancer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RandomBalancer")
            .field("group_id", &self.group_id)
            .field("generation", &self.generation)
            .finish_non_exhaustive()
    }
}

impl RandomBalancer {
    /// Creates a Random balancer using `source` for `(group_id, generation)`.
    #[must_use]
    pub fn new(
        group_id: UpstreamGroupId,
        generation: RuntimeGeneration,
        source: Arc<dyn RandomSource>,
    ) -> Self {
        Self {
            group_id,
            generation,
            source,
        }
    }

    /// Creates a Random balancer from validated [`RandomConfig`].
    pub fn from_config(
        group_id: UpstreamGroupId,
        generation: RuntimeGeneration,
        config: &RandomConfig,
    ) -> Result<Self, LoadBalancerError> {
        let source: Arc<dyn RandomSource> = match config.source() {
            RandomSourceConfig::System => Arc::new(SystemRandomSource::try_new()?),
            RandomSourceConfig::Custom(src) => Arc::clone(src),
        };
        Ok(Self::new(group_id, generation, source))
    }

    fn verify_scope(&self, input: &SelectionInput<'_>) -> Result<(), LoadBalancerError> {
        if input.generation() != self.generation {
            return Err(LoadBalancerError::IncompatibleState {
                expected_generation: Some(self.generation),
                actual_generation: input.generation(),
                reason: Arc::from("random balancer instance is pinned to another generation"),
            });
        }
        if input.group_id() != &self.group_id {
            return Err(LoadBalancerError::IncompatibleState {
                expected_generation: Some(self.generation),
                actual_generation: input.generation(),
                reason: Arc::from("random balancer instance is bound to another upstream group"),
            });
        }
        Ok(())
    }
}

impl LoadBalancingAlgorithm for RandomBalancer {
    fn id(&self) -> &AlgorithmId {
        &AlgorithmId::RANDOM
    }

    fn requirements(&self) -> AlgorithmRequirements {
        AlgorithmRequirements {
            statefulness: AlgorithmStatefulness::Stateless,
            request_key: RequestKeyRequirement::None,
        }
    }

    fn select_from_eligible(
        &self,
        input: &SelectionInput<'_>,
        eligible: &EligibleCandidates<'_>,
    ) -> Result<BackendCandidate, LoadBalancerError> {
        self.verify_scope(input)?;
        let len = eligible.len();
        if len == 0 {
            return Err(LoadBalancerError::NoEligibleCandidates {
                group_id: input.group_id().clone(),
                generation: input.generation(),
            });
        }
        if len == 1 {
            return eligible
                .get(0)
                .cloned()
                .ok_or_else(|| LoadBalancerError::InternalFailure {
                    reason: Arc::from("single-candidate slice unexpectedly empty"),
                    source: None,
                });
        }

        let idx = unbiased_index(self.source.as_ref(), len)?;
        eligible
            .get(idx)
            .cloned()
            .ok_or_else(|| LoadBalancerError::InternalFailure {
                reason: Arc::from("random index out of bounds"),
                source: None,
            })
    }
}

fn unbiased_index(source: &dyn RandomSource, len: usize) -> Result<usize, LoadBalancerError> {
    let bound = u64::try_from(len).map_err(|_| LoadBalancerError::InternalFailure {
        reason: Arc::from("candidate count exceeds u64"),
        source: None,
    })?;
    let rem = (u64::MAX % bound).wrapping_add(1) % bound;
    let limit = if rem == 0 {
        None
    } else {
        Some(u64::MAX - (rem - 1))
    };

    // Bounded rejection loop prevents modulo bias while refusing to hang on faulty mocks.
    for _ in 0..128 {
        let sample = source.next_u64()?;
        if let Some(upper) = limit
            && sample >= upper
        {
            continue;
        }
        let idx =
            usize::try_from(sample % bound).map_err(|_| LoadBalancerError::InternalFailure {
                reason: Arc::from("random index conversion overflow"),
                source: None,
            })?;
        return Ok(idx);
    }

    Err(LoadBalancerError::RandomSourceUnavailable {
        reason: Arc::from("random source failed rejection sampling within bounded attempts"),
        source: None,
    })
}

/// Static factory for [`AlgorithmId::RANDOM`].
#[derive(Debug, Clone, Copy, Default)]
pub struct RandomFactory;

impl AlgorithmFactory for RandomFactory {
    fn id(&self) -> &AlgorithmId {
        &AlgorithmId::RANDOM
    }

    fn requirements(&self) -> AlgorithmRequirements {
        AlgorithmRequirements {
            statefulness: AlgorithmStatefulness::Stateless,
            request_key: RequestKeyRequirement::None,
        }
    }

    fn create(
        &self,
        group_id: UpstreamGroupId,
        generation: RuntimeGeneration,
        config: &AlgorithmConfig,
    ) -> Result<Arc<dyn LoadBalancingAlgorithm>, LoadBalancerError> {
        match config {
            AlgorithmConfig::Random(cfg) => Ok(Arc::new(RandomBalancer::from_config(
                group_id, generation, cfg,
            )?)),
            other => Err(LoadBalancerError::InvalidConfiguration {
                reason: Arc::from(format!(
                    "expected random config, got '{}'",
                    other.algorithm_id()
                )),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::sync::Arc;

    use taiz_domain::{
        BackendCandidate, BackendId, RuntimeGeneration, UpstreamCandidates, UpstreamEndpoint,
        UpstreamGroupId,
    };

    use super::{RandomBalancer, SeededRandomSource};
    use crate::algorithms::LoadBalancingAlgorithm;
    use crate::model::{AllEligibleFilter, EligibleCandidates, RandomConfig, SelectionInput};

    #[test]
    fn seeded_random_produces_identical_sequences_for_same_seed() -> Result<(), Box<dyn Error>> {
        let gid = UpstreamGroupId::new("g-unit-rand")?;
        let gen1 = RuntimeGeneration::new(1);
        let ep = UpstreamEndpoint::parse("http://127.0.0.1:8080")?;
        let cands = UpstreamCandidates::new(
            gid.clone(),
            gen1,
            vec![
                BackendCandidate::new(BackendId::new("b1")?, ep.clone()),
                BackendCandidate::new(BackendId::new("b2")?, ep.clone()),
                BackendCandidate::new(BackendId::new("b3")?, ep),
            ],
        )?;
        let eligible = EligibleCandidates::filter(&cands, &AllEligibleFilter)?;
        let input = SelectionInput::new(&cands);

        let r1 = RandomBalancer::from_config(
            gid.clone(),
            gen1,
            &RandomConfig::with_source(Arc::new(SeededRandomSource::new(99))),
        )?;
        let r2 = RandomBalancer::from_config(
            gid,
            gen1,
            &RandomConfig::with_source(Arc::new(SeededRandomSource::new(99))),
        )?;

        for _ in 0..8 {
            assert_eq!(
                r1.select_from_eligible(&input, &eligible)?,
                r2.select_from_eligible(&input, &eligible)?
            );
        }
        Ok(())
    }
}
