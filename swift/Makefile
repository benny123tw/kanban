APP := $(CURDIR)/.build/Kanban.app
DEBUG_SWIFT := KANBAN_RUST_PROFILE=debug swift
RELEASE_SWIFT := KANBAN_RUST_PROFILE=release swift
DEBUG_BUILD := --scratch-path .build/debug-swiftpm
RELEASE_BUILD := --scratch-path .build/release-swiftpm -c release

export DATA_DIR

.PHONY: bindings build test app run smoke release-bindings

bindings:
	bash scripts/prepare-bindings.sh debug

build: bindings
	$(DEBUG_SWIFT) build $(DEBUG_BUILD)

test: bindings
	$(DEBUG_SWIFT) test $(DEBUG_BUILD)

release-bindings:
	bash scripts/prepare-bindings.sh release

app: release-bindings
	$(RELEASE_SWIFT) build $(RELEASE_BUILD)
	bash scripts/bundle-app.sh "$$($(RELEASE_SWIFT) build $(RELEASE_BUILD) --show-bin-path)/Kanban" "$(APP)"

run: app
	@if [ -n "$$DATA_DIR" ]; then \
		open "$(APP)" --args --data-dir "$$DATA_DIR"; \
	else \
		open "$(APP)"; \
	fi

smoke: app
	bash scripts/smoke-app.sh "$(APP)"
