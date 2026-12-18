# Zenith Options Contract

Capped, cash-settled option series on Stellar/Soroban. Every issued whole option is fully collateralized to its configured maximum payout in USDC.

## Public API

All items below are exported from `src/lib.rs`.

### Types

#### `ContractError`

Error enum returned by every fallible entry point.

| Variant | Meaning |
| --- | --- |
| `AlreadyInitialized` | `initialize` called more than once. |
| `NotInitialized` | Contract has not been initialized. |
| `NotFound` | Referenced series or record does not exist. |
| `InvalidSeries` | Series parameters are invalid, or the series is settled/expired. |
| `InvalidQuantity` | Quantity is zero or negative. |
| `InsufficientBalance` | Sender holds fewer units than requested. |
| `NotSettled` | Operation requires a settled series. |
| `AlreadySettled` | Series has already been settled. |
| `NotExpired` | Series expiry has not yet passed. |
| `InvalidFixing` | Supplied fixing price is invalid. |
| `ArithmeticOverflow` | Checked arithmetic overflowed. |
| `CollateralInvariant` | Collateral accounting invariant was violated. |
| `Unauthorized` | Caller is not authorized for the operation. |
| `InvalidRecipient` | Recipient address is not allowed. |
| `InvalidExpiry` | Expiry timestamp is not in the future. |

#### `OptionSeries`

Stored state for a single option series.

| Field | Type | Description |
| --- | --- | --- |
| `id` | `u64` | Series identifier. |
| `underlying` | `String` | Underlying asset symbol. |
| `strike` | `i128` | Strike price in USDC fixed-point units (7 decimals). |
| `expiry` | `u64` | Expiry timestamp. |
| `is_call` | `bool` | `true` for a call, `false` for a put. |
| `max_payout_per_contract` | `i128` | Maximum cash payout per whole option, in USDC fixed-point units. |
| `issuer` | `Address` | Address that created the series. |
| `total_supply` | `i128` | Total units ever minted. |
| `remaining_supply` | `i128` | Units still outstanding. |
| `collateral_total` | `i128` | Total collateral deposited. |
| `paid_total` | `i128` | Total payout paid on settlement. |
| `fixing_price` | `i128` | Settlement fixing price. |
| `settled` | `bool` | Whether the series has been settled. |
| `residual_released` | `bool` | Whether residual collateral has been released. |

#### `ZenithOptions`

The contract type; all entry points below are methods on it.

### Functions

#### `initialize(env, admin, oracle, usdc) -> Result<(), ContractError>`

Configure the collateral token and the two privileged protocol roles. Requires `admin` auth. Errors: `AlreadyInitialized`.

#### `set_oracle(env, admin, oracle) -> Result<(), ContractError>`

Rotate the settlement authority. Existing series keep their recorded fixings. Requires `admin` auth. Errors: `NotInitialized`, `Unauthorized`.

#### `create_series(env, admin, underlying, strike, expiry, is_call, max_payout_per_contract) -> Result<u64, ContractError>`

Register a capped, cash-settled option series and return its id. Requires `admin` auth. Errors: `NotInitialized`, `Unauthorized`, `InvalidSeries`, `InvalidExpiry`, `ArithmeticOverflow`.

#### `mint(env, admin, series_id, holder, quantity) -> Result<i128, ContractError>`

Deposit capped-payout collateral and mint option units to `holder`; returns the collateral deposited. Quantities use 7-decimal fixed point. Requires `admin` auth. Errors: `Unauthorized`, `InvalidQuantity`, `NotFound`, `InvalidSeries`, `ArithmeticOverflow`.

#### `transfer(env, from, to, series_id, quantity) -> Result<(), ContractError>`

Transfer option units before settlement. Requires `from` auth. Errors: `InvalidQuantity`, `NotFound`, `InvalidSeries`, `InvalidRecipient`, `InsufficientBalance`, `ArithmeticOverflow`.
