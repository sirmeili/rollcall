// What e2e/release/seed.ts puts on the release stack, for the release specs to look for.

export const PASSWORD = "release password 123";
export const ADMIN = "release-admin";
export const REQUESTER = "release-requester";

// The scanner the scan simulator scans with, on Devices.
export const SCANNER = { id: "release-sim", name: "Release scanner" };

// The products the simulator's tags make, and their spools. Black PLA has one spool and a
// low-stock threshold of 2, so it is below its threshold and on the Shopping list.
export const BLACK = { name: "Black PLA Basic", color: "000000FF", spools: 1, threshold: 2 };
export const RED = { name: "Red PLA Basic", color: "C12E1FFF", spools: 2 };

// The Requester's print request, for Red PLA.
export const REQUEST_TITLE = "Release check bracket";

// The version the candidate image was built to report, as the server's deploy tests read it.
export const EXPECTED_VERSION = process.env.ROLLCALL_EXPECTED_VERSION ?? "dev";
