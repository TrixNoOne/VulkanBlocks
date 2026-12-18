import json
from pathlib import Path

from core.params import (
    V5_EMISSION_ERA_BLOCKS,
    V5_INITIAL_SUBSIDY,
    V5_SUBSIDY_RETENTION_DENOMINATOR,
    V5_SUBSIDY_RETENTION_NUMERATOR,
    v5_block_subsidy,
    v5_issued_through_height,
    v5_total_supply_units,
)


VECTORS = json.loads(
    (Path(__file__).parents[2] / "vectors" / "v5_emission.json").read_text()
)


def test_v5_subsidy_matches_shared_vectors():
    assert VECTORS["initial_subsidy_units"] == V5_INITIAL_SUBSIDY
    assert VECTORS["emission_era_blocks"] == V5_EMISSION_ERA_BLOCKS
    assert VECTORS["retention_numerator"] == V5_SUBSIDY_RETENTION_NUMERATOR
    assert VECTORS["retention_denominator"] == V5_SUBSIDY_RETENTION_DENOMINATOR
    for vector in VECTORS["subsidy_by_height"]:
        assert v5_block_subsidy(vector["height"]) == vector["subsidy_units"]


def test_v5_cumulative_issuance_matches_shared_vectors():
    for vector in VECTORS["issued_by_height"]:
        assert v5_issued_through_height(vector["height"]) == vector["units"]
    assert v5_total_supply_units() == VECTORS["total_supply_units"]
