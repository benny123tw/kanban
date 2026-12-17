APP := $(CURDIR)/.build/Kanban.app
DEV_APP := $(CURDIR)/.build/Kanban Dev.app
DEBUG_SWIFT := KANBAN_RUST_PROFILE=debug swift
RELEASE_SWIFT := KANBAN_RUST_PROFILE=release swift
DEBUG_BUILD := --scratch-path .build/debug-swiftpm
RELEASE_BUILD := --scratch-path .build/release-swiftpm -c release

export DATA_DIR

.PHONY: bindings build test build-tests retest release-bindings release-helpers release-swift compile app release dmg run smoke

bindings:
	bash scripts/prepare-bindings.sh debug

build: bindings
	$(DEBUG_SWIFT) build $(DEBUG_BUILD)

test: bindings
	$(DEBUG_SWIFT) test $(DEBUG_BUILD)

build-tests: bindings
	$(DEBUG_SWIFT) build --build-tests $(DEBUG_BUILD)

# Runs the tests that `build-tests` or `test` built.
retest:
	$(DEBUG_SWIFT) test --skip-build $(DEBUG_BUILD)

release-bindings:
	bash scripts/prepare-bindings.sh release

# Cargo locks the target directory, so the bindings, which Swift waits for, come first also under `-j`.
release-helpers: release-bindings
	cd "$(CURDIR)/.." && cargo build --release --locked -p kanban-cli -p kanban-hook

release-swift: release-bindings
	$(RELEASE_SWIFT) build $(RELEASE_BUILD)

compile: release-helpers release-swift

bundle = helpers="$${CARGO_TARGET_DIR:-target}"; \
	case "$$helpers" in /*) ;; *) helpers="$(CURDIR)/../$$helpers" ;; esac; \
	bash scripts/bundle-app.sh "$$($(RELEASE_SWIFT) build $(RELEASE_BUILD) --show-bin-path)/Kanban" "$(1)" "$$helpers/release" $(2)

# Kanban Dev keeps to its own data, tools, and hooks; `release` builds the app with the permanent bundle ID.
app: compile
	$(call bundle,$(DEV_APP),dev)

release: compile
	$(call bundle,$(APP),release)

dmg: release
	bash scripts/make-dmg.sh "$(APP)"

run: app
	@if [ -n "$$DATA_DIR" ]; then \
		open "$(DEV_APP)" --args --data-dir "$$DATA_DIR"; \
	else \
		open "$(DEV_APP)"; \
	fi

smoke: app dmg
	bash scripts/smoke-app.sh "$(APP)" release
	bash scripts/smoke-app.sh "$(DEV_APP)" dev
	bash scripts/smoke-dmg.sh "$(APP)"
