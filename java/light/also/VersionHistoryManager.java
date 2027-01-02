package com.destroystokyo.paper;

/** Plugins ask for this to see whether they are on Paper. There is no older version to tell about. */
public enum VersionHistoryManager {
    INSTANCE;

    public VersionData getVersionData() { return null; }

    public static class VersionData {
        private String oldVersion, currentVersion;
        public String getOldVersion() { return oldVersion; }
        public void setOldVersion(String v) { oldVersion = v; }
        public String getCurrentVersion() { return currentVersion; }
        public void setCurrentVersion(String v) { currentVersion = v; }
    }
}
