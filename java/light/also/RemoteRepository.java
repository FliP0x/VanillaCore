package org.eclipse.aether.repository;

public final class RemoteRepository {
    private final String url;
    private RemoteRepository(String u) { url = u; }
    public String getUrl() { return url; }
    public static final class Builder {
        private final String url;
        public Builder(String id, String kind, String u) { url = u; }
        public Builder setReleasePolicy(RepositoryPolicy p) { return this; }
        public Builder setSnapshotPolicy(RepositoryPolicy p) { return this; }
        public RemoteRepository build() { return new RemoteRepository(url); }
    }
}
