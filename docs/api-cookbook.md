# API Cookbook

## Paper Trading Walkthrough

### 1. Start the backend locally

1. Copy `.env.example` to `.env` and configure as needed.
2. Run `cargo run` to start the backend on port 8081.

### 2. Sign-in-with-wallet auth flow

#### Example Requests/Responses

```bash
# Sign-in request
curl -X POST http://localhost:8081/auth/sign-in -H "Content-Type: application/json" -d '{"wallet_address": "0x1234567890abcdef"}'

# Expected response
{
  "token": "your_jwt_token"
}
```

### 3. Paper-trading walkthrough

#### Account Setup

```bash
curl -X POST http://localhost:8081/account -H "Authorization: Bearer your_jwt_token" -H "Content-Type: application/json" -d '{"name": "My Account"}'
```

#### Watchlist/Alerts

```bash
curl -X POST http://localhost:8081/watchlist -H "Authorization: Bearer your_jwt_token" -H "Content-Type: application/json" -d '{"asset": "BTC/USD"}'
```

#### Open a Position

```bash
curl -X POST http://localhost:8081/positions -H "Authorization: Bearer your_jwt_token" -H "Content-Type: application/json" -d '{"asset": "BTC/USD", "amount": 1, "side": "buy"}'
```

#### Check Positions/Ledger

```bash
curl -X GET http://localhost:8081/positions -H "Authorization: Bearer your_jwt_token"

curl -X GET http://localhost:8081/ledger -H "Authorization: Bearer your_jwt_token"
```

### 4. Live spot-price WebSocket feed

```javascript
const WebSocket = require('ws');
const ws = new WebSocket('ws://localhost:8081/prices');

ws.on('message', function incoming(data) {
  console.log(data);
});
```

### 5. Error Handling

Refer to [Error Catalogue](error-catalogue.md) for detailed error codes and handling.
