PREFIX ?= $(HOME)/.local
BINDIR := $(PREFIX)/bin

.PHONY: build install uninstall clean

build:
	cargo build --release

install: build
	install -d $(BINDIR)
	install -m 0755 target/release/sshim $(BINDIR)/sshim
	@echo "installed: $(BINDIR)/sshim"
	@case ":$$PATH:" in \
		*":$(BINDIR):"*) ;; \
		*) echo "note: $(BINDIR) is not on PATH; add it to your shell config" ;; \
	esac

uninstall:
	rm -f $(BINDIR)/sshim
	@echo "removed:   $(BINDIR)/sshim"

clean:
	cargo clean
