package org.eclipse.aether.graph;

import org.eclipse.aether.artifact.Artifact;

public final class Dependency {
    private final Artifact what;
    public Dependency(Artifact a, String scope) { what = a; }
    public Dependency(Artifact a, String scope, Boolean optional) { what = a; }
    public Dependency(Artifact a, String scope, Boolean optional, java.util.Collection<Exclusion> not) { what = a; }
    public Dependency setExclusions(java.util.Collection<Exclusion> c) { return this; }
    public Dependency setOptional(Boolean b) { return this; }
    public Artifact getArtifact() { return what; }
}
