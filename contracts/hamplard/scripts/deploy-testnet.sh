#!/usr/bin/env sh
set -eu

usage() {
	printf '%s\n' 'Usage: deploy-testnet.sh [--dry-run] [--allow-non-testnet] <optimized-wasm>'
}

dry_run=0
allow_non_testnet=0
wasm_path=""

while [ "$#" -gt 0 ]; do
	case "$1" in
	--dry-run)
		dry_run=1
		;;
	--allow-non-testnet)
		allow_non_testnet=1
		;;
	-h | --help)
		usage
		exit 0
		;;
	-*)
		printf 'Unknown option: %s\n' "$1" >&2
		usage >&2
		exit 1
		;;
	*)
		if [ -n "$wasm_path" ]; then
			printf 'Unexpected argument: %s\n' "$1" >&2
			usage >&2
			exit 1
		fi
		wasm_path=$1
		;;
	esac
	shift
done

if [ -z "$wasm_path" ]; then
	usage >&2
	exit 1
fi

network=${NETWORK:-testnet}

if [ "$network" != "testnet" ] && [ "$allow_non_testnet" -ne 1 ]; then
	printf 'Refusing to deploy to non-testnet network "%s" without --allow-non-testnet.\n' "$network" >&2
	exit 1
fi

: "${STELLAR_ACCOUNT:?Set STELLAR_ACCOUNT to the funded account used to deploy and sign __constructor}"
: "${ADMIN_ADDRESS:?Set ADMIN_ADDRESS}"
: "${SECONDARY_ADMIN_ADDRESS:?Set SECONDARY_ADMIN_ADDRESS}"
: "${TREASURY_ADDRESS:?Set TREASURY_ADDRESS}"
: "${DEFAULT_FEE_PCT:?Set DEFAULT_FEE_PCT (0-100)}"
: "${MAX_COURSES_PER_INSTRUCTOR:?Set MAX_COURSES_PER_INSTRUCTOR}"
: "${REFUND_WINDOW_LEDGERS:?Set REFUND_WINDOW_LEDGERS}"
: "${REVOCATION_CHALLENGE_PERIOD:?Set REVOCATION_CHALLENGE_PERIOD}"

if [ ! -f "$wasm_path" ]; then
	printf 'Optimized WASM not found: %s\n' "$wasm_path" >&2
	exit 1
fi

if [ "$dry_run" -eq 1 ]; then
	if command -v stellar >/dev/null 2>&1; then
		admin_signer_address=$(stellar keys public-key "$STELLAR_ACCOUNT" 2>/dev/null || printf '<unresolved>')
	else
		admin_signer_address='<stellar-cli-not-available>'
	fi
	printf '[dry-run] Resolved parameters:\n'
	printf '  Network: %s\n' "$network"
	printf '  WASM path: %s\n' "$wasm_path"
	printf '  Source account: %s (resolved signer: %s)\n' "$STELLAR_ACCOUNT" "$admin_signer_address"
	printf '  Admin: %s\n' "$ADMIN_ADDRESS"
	printf '  Secondary admin: %s\n' "$SECONDARY_ADMIN_ADDRESS"
	printf '  Treasury: %s\n' "$TREASURY_ADDRESS"
	printf '  Default fee: %s%%\n' "$DEFAULT_FEE_PCT"
	printf '  Max courses per instructor: %s\n' "$MAX_COURSES_PER_INSTRUCTOR"
	printf '  Refund window (ledgers): %s\n' "$REFUND_WINDOW_LEDGERS"
	printf '  Revocation challenge period: %s ledgers\n' "$REVOCATION_CHALLENGE_PERIOD"
	printf '[dry-run] Command:\n'
	printf '  stellar keys public-key "%s"\n' "$STELLAR_ACCOUNT"
	printf '  stellar contract deploy --wasm "%s" --source "%s" --network "%s" -- --admin "%s" --secondary_admin "%s" --treasury "%s" --default_fee_pct "%s" --max_courses_per_instructor "%s" --refund_window_ledgers "%s" --revocation_challenge_period "%s"\n' \
		"$wasm_path" \
		"$STELLAR_ACCOUNT" \
		"$network" \
		"$ADMIN_ADDRESS" \
		"$SECONDARY_ADMIN_ADDRESS" \
		"$TREASURY_ADDRESS" \
		"$DEFAULT_FEE_PCT" \
		"$MAX_COURSES_PER_INSTRUCTOR" \
		"$REFUND_WINDOW_LEDGERS" \
		"$REVOCATION_CHALLENGE_PERIOD"
	exit 0
fi

admin_signer_address=$(stellar keys public-key "$STELLAR_ACCOUNT") || {
	printf 'Unable to resolve STELLAR_ACCOUNT identity: %s\n' "$STELLAR_ACCOUNT" >&2
	exit 1
}

if [ "$admin_signer_address" != "$ADMIN_ADDRESS" ]; then
	printf '%s\n' 'STELLAR_ACCOUNT identity must resolve to ADMIN_ADDRESS because the admin must authorize __constructor.' >&2
	exit 1
fi

contract_id=$(stellar contract deploy \
	--wasm "$wasm_path" \
	--source "$STELLAR_ACCOUNT" \
	--network "$network" \
	-- \
	--admin "$ADMIN_ADDRESS" \
	--secondary_admin "$SECONDARY_ADMIN_ADDRESS" \
	--treasury "$TREASURY_ADDRESS" \
	--default_fee_pct "$DEFAULT_FEE_PCT" \
	--max_courses_per_instructor "$MAX_COURSES_PER_INSTRUCTOR" \
	--refund_window_ledgers "$REFUND_WINDOW_LEDGERS" \
	--revocation_challenge_period "$REVOCATION_CHALLENGE_PERIOD")

printf 'Deployed and initialized %s contract: %s\n' "$network" "$contract_id"
printf 'Admin: %s\nSecondary admin: %s\nTreasury: %s\nDefault fee: %s%%\nMax courses per instructor: %s\nRefund window (ledgers): %s\nRevocation challenge period: %s ledgers\n' \
	"$ADMIN_ADDRESS" \
	"$SECONDARY_ADMIN_ADDRESS" \
	"$TREASURY_ADDRESS" \
	"$DEFAULT_FEE_PCT" \
	"$MAX_COURSES_PER_INSTRUCTOR" \
	"$REFUND_WINDOW_LEDGERS" \
	"$REVOCATION_CHALLENGE_PERIOD"