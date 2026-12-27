A PDF can be saved with a password, and one that has a password can be saved without it.

**For the person:** both are under More. Each makes a copy beside the original ("lease (locked).pdf"), and the original stays as it is, so a forgotten password takes nothing with it. To change a PDF that has a password, save it without one first; the refusal says so.

**How it is done**
- AES-256, as the PDF standard has it (revision 6), over the whole file, its title too. The copy is read back with the password, and must not open without it.
- The password is typed twice. It is not kept, stands in no error and is wiped after use. The key and all random parts come from the system.
- qpdf and poppler open the copy with the password and refuse it without.
- No new library: it uses the ciphers the reader already has.

